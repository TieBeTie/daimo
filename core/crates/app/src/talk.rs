//! The conversation with the model: one `claude` process, its answers cut into speech and actions as they stream.
//! An action goes out the moment its marker closes; the speech follows in its own time.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use brain::claude::{Claude, ClaudeCfg};
use brain::prompt::{self, Saved};
use brain::protocol::Ev;
use brain::{codex::Codex, connector::Connector};
use speech::{Action, Out, Reply};
use tokio::sync::{mpsc, watch};
use voice::speaker::{ReadyGate, Speaker};

use crate::actions::Actions;
use crate::config::Config;
use crate::log::say_log;

/// What the conversation needs from the files around it.
/// The message that warms the prompt cache before the first question: no word of the person (chats::own_parts).
pub const WARM_UP: &str = "Reply only with [[wait]].";

pub struct Setup {
    pub cfg: Config,
    pub voice_dir: PathBuf,
    pub state_dir: PathBuf,
    pub cwd: PathBuf,
    pub claude_exe: PathBuf,
    pub actions: Arc<Actions>,
    /// what the answers ask of the program: a pack switched on or off
    pub events: tokio::sync::mpsc::UnboundedSender<TalkEvent>,
    /// where the key of the own model is kept: the Credential Manager, a fake one in tests (secret.rs)
    pub keys: Arc<dyn crate::secret::KeyStore>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TalkEvent {
    Connect { pack: String, on: bool },
    /// a setting changed by the model: `[[set: key = value]]`, `[[mode: tutor]]` (key "mode")
    /// `show`: how long the card of the change stays, as the model wrote it (None: no card)
    /// `by`: where the change came from (rules::HAND, VOICE, MODEL), which decides its card (voice/actions.json)
    Set { key: String, value: String, show: Option<Duration>, by: &'static str, deferred: Option<crate::session::Target> },
    /// the model ended its turn with an error (not signed in, limit, no network): said aloud by the session
    Error(String),
    Hint(speech::Hint),
    /// a step the model wrote for a button of one of its hints: kept by the session until that button is pressed
    Step { hint: u32, label: String, body: String, hints: Vec<u32> },
    QuestionWithoutHint,
    /// the model answered with reasoning only, no words: the session says say.only_thought instead of silence
    OnlyThought,
    SilentWait,
    Look,
}

struct Turn {
    reply: Reply,
    silent: bool, // the warm-up: its answer is not spoken
    mute_speech: bool,
    question: bool,
    hint_sent: bool,
    sent: Instant,
    first_text: bool,
    announced: bool,
    used_tool: bool,
    capture: Option<(String, String)>,
    handoff_sent: bool,
    /// reasoning came in this turn (Ev::Thinking)
    thought: bool,
    /// Daimo cut this turn itself (Talk::cancel): its error is not shown
    cut: bool,
}

/// The conversation, for the speaker's thread: see [`drain_now`].
static DRAIN: std::sync::OnceLock<std::sync::Weak<Shared>> = std::sync::OnceLock::new();

/// The speaker is about to run dry (`Event::RunningDry`): what the answer gathered meanwhile goes out now as one piece,
/// up to its last comma or period, so that it is synthesised by the time the sound ends.
pub fn drain_now() {
    let Some(s) = DRAIN.get().and_then(|w| w.upgrade()) else { return };
    let outs = {
        let mut t = s.turn.lock().unwrap();
        if t.silent {
            return;
        }
        t.reply.drain()
    };
    handle(&s, outs);
}

struct Shared {
    speaker: Speaker,
    /// who answers now ("claude", "codex", "api") and with which model: a chat that starts is noted with them on
    /// Daimo's side (chats::remember)
    author: Mutex<(String, String)>,
    /// what is said by itself while something takes long (voice/wait_phrases.json)
    waiting: Mutex<Option<voice::filler::Waiting>>,
    /// the model runs a command now: its wait is "command", otherwise "think"
    tool_running: AtomicBool,
    /// the count of tools started and when the last began: a long one gets «Дождаться» and «Остановить»
    tool_started: Mutex<(u64, Instant)>,
    /// the phrase said last for each kind of action, not to say it twice in a row
    last_phrase: Mutex<std::collections::HashMap<String, usize>>,
    /// the tokens of the conversation at the last turn, as the platform reported them: the blocks of a mode count them
    context_tokens: Arc<std::sync::atomic::AtomicU64>,
    /// Codex said its thread is broken (brain::codex::BROKEN_THREAD): the next message starts a new one
    fresh_thread: AtomicBool,
    /// since when nothing was heard and no text came in this turn
    quiet: Mutex<Instant>,
    actions: Arc<Actions>,
    api_workspace: Mutex<Option<PathBuf>>,
    history: Mutex<crate::handoff::History>,
    pending_handoff: Mutex<crate::handoff::Pending>,
    /// the folder of the buffers of the chats (state folder), and the metric of the handoff of this turn when
    /// config.json handoff_metric is on: its context and the provider's count of input tokens
    state_dir: PathBuf,
    handoff_metric: Option<Mutex<Option<(String, Option<u64>)>>>,
    last_turn_failed: AtomicBool,
    turn: Mutex<Turn>,
    idle: watch::Sender<bool>,
    session_file: Mutex<PathBuf>,
    saved: Mutex<Saved>,
    events: tokio::sync::mpsc::UnboundedSender<TalkEvent>,
    captured: Mutex<String>, // the text of a silent turn, for ask_quietly
    /// the reasoning of a thinking model in this turn, never spoken: it goes to the journal as one event before the
    /// words that follow it, for the chip «Размышления» of the chat
    thinking: Mutex<String>,
    remote_url: Mutex<Option<String>>,
    stopping: AtomicBool,
    sync_visuals: AtomicBool,
    complaints: PathBuf,
    /// the shortest piece of an answer to speak, from the config
    speech_min_len: usize,
    speech_first_words: usize,
    speech_first_comma_min: usize,
}

/// A fresh answer, cut into pieces of at least `min_len` characters.
fn new_reply(synchronised: bool, min_len: usize, first_words: usize, first_comma_min: usize) -> Reply {
    // the synchronised (demo) reply speaks by sentences only: no first piece by words
    let words = if synchronised { 0 } else { first_words };
    if synchronised { Reply::synchronised() } else { Reply::new().rest_whole(speech::rest_whole()) }
        .min_len(min_len)
        .first_words(words)
        .first_comma_min(first_comma_min)
}

/// Why a switch of the chat did not happen: the summary of the conversation could not be made, or the chosen model did
/// not start (the conversation before goes on).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwitchError {
    Compact(String),
    Start(String),
}

pub struct Talk {
    fresh_provider_chat: bool,
    setup: Setup,
    shared: Arc<Shared>,
    claude: Option<Connector>,
    reader: Option<tokio::task::JoinHandle<()>>,
    idle_rx: watch::Receiver<bool>,
    /// the last message as it went to the model, to be repeated after a pack is connected
    pub last_message: String,
    /// the connectors in the mode «auto» connected for the request running now: let go when it is done
    auto_on: std::collections::BTreeSet<String>,
}

impl Talk {
    pub fn new(setup: Setup, speaker: Speaker) -> Self {
        let (idle, idle_rx) = watch::channel(true);
        let mode = setup.cfg.prompt.clone();
        let shared = Arc::new(Shared {
            speaker,
            author: Mutex::new((String::new(), String::new())),
            waiting: Mutex::new(voice::filler::Waiting::load(&setup.voice_dir.join("wait_phrases.json"), &setup.cfg.locale)),
            tool_running: AtomicBool::new(false),
            tool_started: Mutex::new((0, Instant::now())),
            last_phrase: Mutex::new(Default::default()),
            context_tokens: Default::default(),
            fresh_thread: AtomicBool::new(false),
            quiet: Mutex::new(Instant::now()),
            actions: setup.actions.clone(),
            api_workspace: Mutex::new(None),
            history: Mutex::new(crate::handoff::History::new(setup.cfg.handoff())),
            pending_handoff: Mutex::default(),
            state_dir: setup.state_dir.clone(),
            handoff_metric: setup.cfg.handoff_metric.then(Mutex::default),
            last_turn_failed: AtomicBool::new(false),
            turn: Mutex::new(Turn {
                reply: new_reply(false, setup.cfg.speech_min_len, setup.cfg.speech_first_words, setup.cfg.speech_first_comma_min),
                silent: true,
                mute_speech: false,
                question: false,
                hint_sent: false,
                sent: Instant::now(),
                first_text: false,
                announced: false,
                used_tool: false,
                capture: None,
                handoff_sent: false,
                thought: false,
                cut: false,
            }),
            idle,
            session_file: Mutex::new(provider_session_file(&setup.cfg, &setup.state_dir, &mode)),
            events: setup.events.clone(),
            captured: Mutex::new(String::new()),
            thinking: Mutex::new(String::new()),
            remote_url: Mutex::new(None),
            stopping: AtomicBool::new(false),
            saved: Mutex::new(Saved { id: String::new(), prompt: String::new(), cwd: None, remote: None }),
            sync_visuals: AtomicBool::new(setup.cfg.mode_is(&setup.cfg.prompt, |m| m.steps)),
            complaints: setup.voice_dir.join("complaints"),
            speech_min_len: setup.cfg.speech_min_len,
            speech_first_words: setup.cfg.speech_first_words,
            speech_first_comma_min: setup.cfg.speech_first_comma_min,
        });
        let _ = DRAIN.set(Arc::downgrade(&shared));
        fill_silences(Arc::downgrade(&shared));
        Self { setup, shared, claude: None, reader: None, idle_rx, last_message: String::new(), fresh_provider_chat: false, auto_on: Default::default() }
    }

    pub fn alive(&mut self) -> bool {
        self.claude.as_mut().is_some_and(Connector::alive)
    }

    /// Starts the process on the saved conversation of this prompt, or on a new one.
    pub async fn start(&mut self) -> Result<(), String> {
        self.stop().await;
        let s = &self.setup;
        self.shared.sync_visuals.store(s.cfg.mode_is(&s.cfg.prompt, |m| m.steps), Ordering::SeqCst);
        let mode = &s.cfg.prompt;
        // the memory of this user (memory.rs): a new chat has read none of it; its index and the rules of the mode are
        // in the constant part of the prompt
        let memory = s.actions.memory.clone();
        if let Some(m) = &memory {
            m.new_chat();
        }
        let place = prompt::Place {
            workspace: s.cfg.workspace.clone(),
            own: crate::config::user_file().parent().map(PathBuf::from),
            words: s.cfg.prompt_words(),
            // «Память Daimo» off: the model keeps its own memory, Daimo's is not named to it
            memory: memory.as_ref().filter(|_| s.cfg.memory.daimo).map(|m| m.prompt(&s.voice_dir.join("prompts"), mode)).unwrap_or_default(),
            rules_bytes: memory.as_ref().map_or(0, |m| m.rules_bytes()),
        };
        let rules_dir = memory.as_ref().map_or_else(|| s.voice_dir.join("memory"), |m| m.dir().to_path_buf());
        let structured_tools = s.cfg.brain == "api" && !s.actions.dry.load(Ordering::SeqCst)
            && crate::config::read(&s.voice_dir.join("config.json")).is_some_and(|raw| {
                let o = &raw["openai"];
                o["tools"] != false && crate::own_model::tools_of(o, o["model"].as_str().unwrap_or_default())
            });
        // Daimo's tools run for «Инструменты Daimo» on for Claude or Codex, and always for an own model (its native
        // calls and its markers alike). The grammar of the markers goes to the prompt of a model that calls no tools.
        s.actions.tools_on.store(s.cfg.daimo_tools_on_in(&s.cfg.prompt), Ordering::SeqCst);
        s.actions.memory_on.store(s.cfg.memory.daimo, Ordering::SeqCst);
        *s.actions.tools_off.lock().unwrap() = s.cfg.daimo_tools_off_in(&s.cfg.prompt);
        let marker_tools = !structured_tools && s.cfg.daimo_tools_on_in(&s.cfg.prompt);
        let grammar = (!structured_tools).then(|| s.actions.tools.as_ref().map(|t| crate::api_tools::grammar_for(t, marker_tools, s.cfg.memory.daimo, &s.cfg.daimo_tools_off_in(&s.cfg.prompt)))).flatten().unwrap_or_default();
        let packs = s.cfg.packs_prompt(&self.auto_on, structured_tools);
        let extra = if grammar.is_empty() { packs } else { format!("{packs}\n{grammar}") };
        // the components of the settings, one line each; their keys, values and the models it may switch to by itself
        // for a hard question come on request ([[set: assistant]])
        let extra = format!("{extra}\n\n{}", crate::settings::prompt_lines());
        let own = s.cfg.modes.prompt_of(mode, &s.voice_dir.join("prompts")).map_err(|e| format!("prompt: {e}"))?;
        let p = prompt::build_from(&own, &rules_dir, mode, &extra, &place);
        std::fs::create_dir_all(&s.state_dir).map_err(|e| e.to_string())?;
        let system = s.state_dir.join("voice-system-rs.txt");
        std::fs::write(&system, &p.text).map_err(|e| e.to_string())?;
        let saved = if self.fresh_provider_chat {
            None
        } else if s.cfg.brain == "codex" {
            prompt::load_codex(&self.shared.session_file.lock().unwrap())
        } else {
            prompt::load(&self.shared.session_file.lock().unwrap(), &p.hash)
        };
        let cwd =
            saved.as_ref().and_then(|x| x.cwd.clone()).map(PathBuf::from).filter(|d| d.is_dir()).unwrap_or_else(|| {
                if s.cfg.brain == "codex" {
                    s.cfg.codex.cwd.clone().unwrap_or_else(|| s.cwd.clone())
                } else {
                    s.cwd.clone()
                }
            });
        std::fs::create_dir_all(&cwd).map_err(|e| e.to_string())?;
        let (pack_args, connectors_off) = s.cfg.pack_args(&s.state_dir.join("voice-packs-rs.json"), &self.auto_on)
            .map_err(|e| format!("connectors: {e}"))?;
        let cfg = ClaudeCfg {
            // looked for at each start: Claude Code installed from the menu is found without a restart
            exe: crate::find_claude().unwrap_or_else(|| s.claude_exe.clone()),
            model: s.cfg.model.clone(),
            effort: s.cfg.effort.clone(),
            autocompact: s.cfg.autocompact_arg(),
            permission_mode: s.cfg.permission_mode.clone(),
            system_prompt_file: system,
            cwd: cwd.clone(),
            pack_args,
            connectors_off,
            remote_control: s.cfg.remote_control,
            stderr_log: Some(s.voice_dir.join("claude-stderr.log")),
        };
        let resume = saved.as_ref().map(|x| x.id.clone());
        let reattach = saved.as_ref().and_then(|x| x.remote.clone());
        if let Some(id) = &resume {
            say_log("brain", &format!("{}: continuing {id}", s.cfg.brain));
        }
        *self.shared.saved.lock().unwrap() =
            saved.unwrap_or(Saved { id: String::new(), prompt: p.hash.clone(), cwd: None, remote: None });
        let configured = if s.cfg.brain == "codex" { s.cfg.codex.model.clone().unwrap_or_default() } else { s.cfg.model.clone() };
        crate::journal::set_author(Some(&s.cfg.brain), Some(&configured));
        *self.shared.author.lock().unwrap() = (s.cfg.brain.clone(), configured.clone());
        let (claude, rx) = match s.cfg.brain.as_str() {
            "claude" => {
                let (c, rx) = Claude::start(&cfg, resume.as_deref(), reattach.as_deref())
                    .await
                    .map_err(|e| format!("claude: {e}"))?;
                (Connector::Claude(c), rx)
            }
            "codex" => {
                let raw = crate::config::read(&s.voice_dir.join("config.json")).ok_or("voice/config.json is not readable")?;
                let exe = crate::draw::codex_exe(&raw).ok_or("Codex executable not found")?;
                let (c, rx) = Codex::start(
                    &exe,
                    s.cfg.codex.model.as_deref(),
                    s.cfg.codex.effort.clone(),
                    &cwd,
                    &p.text,
                    resume.as_deref(),
                    &s.cfg.codex.sandbox,
                    &s.voice_dir.join("codex-stderr.log"),
                )
                .await?;
                say_log("brain", "Codex connected");
                (Connector::Codex(c), rx)
            }
            "api" => {
                let raw = crate::config::read(&s.voice_dir.join("config.json")).ok_or("voice/config.json is not readable")?;
                let o = &raw["openai"];
                let cfg = brain::api::ApiCfg {
                    base_url: o["base_url"].as_str().unwrap_or("https://api.openai.com/v1").to_string(),
                    model: o["model"].as_str().ok_or("config.json: openai.model is missing")?.to_string(),
                    key: crate::secret::api_key(o, s.keys.as_ref()),
                    max_history: o["max_history"].as_u64().ok_or("config.json: openai.max_history is missing")? as usize,
                    system: p.text.clone(),
                    tool_rounds: s.cfg.tool_harness.tool_rounds,
                    research: s.cfg.tool_harness.research.clone(),
                };
                say_log("brain", &format!("API {} at {}", cfg.model, cfg.base_url));
                let workspace = std::path::Path::new(&s.cfg.workspace);
                let workspace = if workspace.is_dir() { workspace } else { &cwd };
                // a model the check found without tool calling is text only: its commands work from its text
                let tools = (!s.actions.dry.load(Ordering::SeqCst) && o["tools"].as_bool() != Some(false) && crate::own_model::tools_of(o, &cfg.model))
                    .then(|| crate::api_tools::for_workspace(workspace, s.cfg.exec(Some(&crate::exec::outputs_dir(&s.state_dir))), s.cfg.tool_harness.clone(), s.actions.memory.clone())).flatten();
                *self.shared.api_workspace.lock().unwrap() = tools.as_ref().map(|_| workspace.to_path_buf());
                // which way the model gets Daimo's tools: by the API schema, or as markers in its prompt (text only)
                say_log("brain", &format!("API tools: {}", if tools.is_some() { "schema" } else { "markers" }));
                let (c, rx) = brain::api::Api::start_with_tools(cfg, &s.state_dir, resume.as_deref(), tools)?;
                (Connector::Api(c), rx)
            }
            other => return Err(format!("Unsupported brain: {other}")),
        };
        let shared = self.shared.clone();
        shared.stopping.store(false, Ordering::SeqCst);
        self.reader = Some(tokio::spawn(read_events(shared, rx)));
        self.claude = Some(claude);
        self.fresh_provider_chat = false;
        let _ = self.shared.idle.send(true);
        Ok(())
    }

    pub fn mode(&self) -> &str {
        &self.setup.cfg.prompt
    }

    /// The conversation in the Claude app (Remote Control), once it is connected.
    pub fn remote_url(&self) -> Option<String> {
        self.shared.remote_url.lock().unwrap().clone()
    }

    /// The state folder of Daimo: the pointers of the chats, the history of the own model, the versions.
    pub fn state_dir(&self) -> PathBuf {
        self.setup.state_dir.clone()
    }

    /// Where the key of the own model is kept (Setup `keys`).
    pub fn keys(&self) -> Arc<dyn crate::secret::KeyStore> {
        self.setup.keys.clone()
    }

    pub fn codex_thread(&self) -> Option<String> {
        if self.setup.cfg.brain != "codex" {
            return None;
        }
        let file = self.shared.session_file.lock().unwrap();
        prompt::load_codex(&file).map(|saved| saved.id)
    }

    /// A setting changed by voice or by Daimo itself: the same Set the model's [[set]] sends, with its source.
    pub fn set(&self, key: &str, value: String, by: &'static str, deferred: Option<crate::session::Target>) {
        let _ = self.shared.events.send(TalkEvent::Set { key: key.into(), value, show: None, by, deferred });
    }

    pub fn mute_reply_speech(&self) {
        self.shared.turn.lock().unwrap().mute_speech = true;
    }

    /// A reply written beforehand (the step of a hint button) played as the model's own: gotos wait for their window,
    /// hints for their turn, the speech after them.
    pub fn play(&self, text: &str, hints: Vec<u32>) {
        self.shared.turn.lock().unwrap().mute_speech = false;
        let mut reply = Reply::replaying(hints);
        let mut outs = reply.feed(text, false);
        outs.extend(reply.finish());
        handle_as(&self.shared, outs, true);
    }

    /// «Инструменты Daimo» per assistant: the next start of the model has the tool grammar in its prompt or not.
    pub fn set_daimo_tools(&mut self, tools: std::collections::BTreeMap<String, bool>, off: std::collections::BTreeMap<String, Vec<String>>) {
        self.setup.cfg.daimo_tools = tools;
        self.setup.cfg.daimo_tool_off = off;
    }

    /// «Память Daimo»: the next start of the model keeps memory in Daimo's or in its own.
    pub fn set_memory_daimo(&mut self, on: bool) {
        self.setup.cfg.memory.daimo = on;
    }

    /// The folder of the model's own memory, for the tab «Память» with Daimo's memory off: Claude Code's memory of
    /// the folder it runs in; none known for the others.
    pub fn model_memory(&self) -> Option<PathBuf> {
        let home = dirs_home()?;
        (self.setup.cfg.brain == "claude").then(|| crate::chats::project_dir(&home.join(".claude"), &self.setup.cwd).join("memory"))
    }

    /// The language of the words the prompt names: the next start of the model is in it.
    pub fn set_locale(&mut self, lang: &str) {
        self.setup.cfg.locale = lang.into();
        // what is said by itself speaks the new language from the next wait
        *self.shared.waiting.lock().unwrap() = voice::filler::Waiting::load(&self.setup.voice_dir.join("wait_phrases.json"), lang);
    }

    /// Switch providers without touching either saved conversation.
    pub async fn set_brain(&mut self, brain: &str, running: bool) -> Result<(), String> {
        self.stop().await;
        *self.shared.pending_handoff.lock().unwrap() = crate::handoff::Pending::default();
        let s = &mut self.setup;
        s.cfg.brain = brain.into();
        *self.shared.session_file.lock().unwrap() = provider_session_file(&s.cfg, &s.state_dir, &s.cfg.prompt);
        *self.shared.remote_url.lock().unwrap() = None;
        self.last_message.clear();
        if running {
            self.start().await?;
        }
        Ok(())
    }

    pub fn has_chat(&self, brain: &str) -> bool {
        let mut target = self.setup.cfg.clone();
        target.brain = brain.into();
        prompt::load_codex(&provider_session_file(&target, &self.setup.state_dir, &target.prompt)).is_some()
    }

    pub fn has_handoff_history(&self) -> bool {
        !self.shared.history.lock().unwrap().is_empty()
    }

    pub fn has_compact(&self, tokens: usize) -> bool {
        self.shared.history.lock().unwrap().compact(tokens).is_some()
    }

    fn reset_handoff(&self) {
        self.shared.history.lock().unwrap().clear();
        *self.shared.pending_handoff.lock().unwrap() = crate::handoff::Pending::default();
    }

    /// The tool of the model running now, by its count in this conversation, and for how long.
    pub fn running_tool(&self) -> Option<(u64, Duration)> {
        let (seq, at) = *self.shared.tool_started.lock().unwrap();
        self.shared.tool_running.load(Ordering::SeqCst).then(|| (seq, at.elapsed()))
    }

    /// `summarise`: a new summary may be asked of the model of the conversation; without it (its limit, a failed
    /// attempt) the compact made before or the recent messages go.
    pub async fn switch_chat(&mut self, target: &str, choice: crate::handoff::Choice, tokens: usize, summarise: bool) -> Result<(), SwitchError> {
        use crate::handoff::Choice;
        let context = match choice {
            Choice::Recent => self.shared.history.lock().unwrap().excerpt(tokens),
            Choice::Continue | Choice::Compact if !summarise => self.shared.history.lock().unwrap().unsummarised(tokens),
            Choice::Continue | Choice::Compact => self.make_compact(tokens).await.map_err(SwitchError::Compact)?,
        };
        self.start_with_context(target, None, choice != Choice::Continue, context).await
    }

    /// A branch of a chat (docs/daimo-chat-branching-research.md): a new chat of `target` with the model and effort
    /// of `cfg`, whose first message carries `context`, the history of the chat it came from (chats::branch_context).
    /// A start that fails gives the chat before back and keeps no context.
    pub async fn branch(&mut self, target: &str, cfg: &Config, context: String) -> Result<(), SwitchError> {
        self.reset_handoff();
        self.start_with_context(target, Some(cfg), true, context).await
    }

    /// The model of `target` started on its saved chat or a new one (`fresh`), with `context` for its first message;
    /// `cfg` names the models and efforts it starts with (None: those of now).
    async fn start_with_context(&mut self, target: &str, cfg: Option<&Config>, fresh: bool, context: String) -> Result<(), SwitchError> {
        let before = self.setup.cfg.clone();
        let old_file = self.shared.session_file.lock().unwrap().clone();
        self.stop().await;
        self.setup.cfg.brain = target.into();
        if let Some(c) = cfg {
            let s = &mut self.setup.cfg;
            (s.model, s.effort, s.codex.model, s.codex.effort) = (c.model.clone(), c.effort.clone(), c.codex.model.clone(), c.codex.effort.clone());
        }
        self.fresh_provider_chat = fresh;
        let path = provider_session_file(&self.setup.cfg, &self.setup.state_dir, &self.setup.cfg.prompt);
        *self.shared.session_file.lock().unwrap() = path;
        *self.shared.remote_url.lock().unwrap() = None;
        if let Err(error) = self.start().await {
            self.setup.cfg = before;
            *self.shared.session_file.lock().unwrap() = old_file;
            self.fresh_provider_chat = false;
            let _ = self.start().await;
            return Err(SwitchError::Start(error));
        }
        self.shared.pending_handoff.lock().unwrap().set(context);
        self.last_message.clear();
        Ok(())
    }

    async fn make_compact(&mut self, tokens: usize) -> Result<String, String> {
        let excerpt = {
            let history = self.shared.history.lock().unwrap();
            if let Some(compact) = history.compact(tokens) {
                return Ok(compact);
            }
            history.source(tokens)
        };
        if excerpt.is_empty() {
            return Ok(String::new());
        }
        let prompt = std::fs::read_to_string(self.setup.voice_dir.join("prompts/handoff.txt"))
            .map_err(|error| format!("handoff prompt: {error}"))?;
        let request = format!("{}\n\n{excerpt}", prompt.trim_end());
        let summary = self.ask_quietly(&request).await;
        if !self.is_idle() || self.shared.last_turn_failed.load(Ordering::SeqCst) || summary.trim().is_empty() {
            self.cancel().await;
            return Err("could not generate a compact for the source conversation".into());
        }
        let mut history = self.shared.history.lock().unwrap();
        history.save_compact(summary);
        Ok(history.compact(tokens).unwrap_or_default())
    }

    /// The packs that are on and the mode of each, for the next start.
    pub fn set_packs(&mut self, on: Vec<String>, modes: std::collections::BTreeMap<String, crate::config::PackMode>) {
        self.setup.cfg.packs_on = on;
        self.setup.cfg.pack_modes = modes;
    }

    /// A connector in the mode «auto» connected for the request now, from the next start.
    pub fn connect_auto(&mut self, key: &str) {
        self.auto_on.insert(key.to_string());
    }

    /// The connectors of the mode «auto» let go: whether any was connected, so that the model starts again without.
    pub fn release_auto(&mut self) -> bool {
        !std::mem::take(&mut self.auto_on).is_empty()
    }

    /// Another mode. fresh: a new conversation (tutor and assistant); else each mode goes on with its own (the
    /// director's is kept apart, so that the tutor's is taken back when Live closes). The process starts again only
    /// if it was running.
    pub async fn set_mode(&mut self, mode: &str, fresh: bool) {
        if self.setup.cfg.prompt != mode {
            self.reset_handoff();
        }
        let running = self.alive();
        self.cancel().await;
        self.stop().await;
        self.setup.cfg.prompt = mode.to_string();
        let file = provider_session_file(&self.setup.cfg, &self.setup.state_dir, mode);
        if fresh {
            prompt::forget(&file);
        }
        *self.shared.session_file.lock().unwrap() = file;
        if running {
            if let Err(e) = self.start().await {
                say_log("claude", &e);
            } else if fresh {
                let _ = self.warm_up().await;
            }
        }
    }

    /// The id of the conversation that is open (empty before the first answer).

    /// The folder Codex works in: config.json codex.cwd, or the tutor's own.
    pub fn codex_cwd(&self) -> PathBuf {
        self.setup.cfg.codex.cwd.clone().unwrap_or_else(|| self.setup.cwd.clone())
    }

    pub async fn delete_codex_thread(&self, id: &str) -> Result<(), String> {
        let raw = crate::config::read(&self.setup.voice_dir.join("config.json")).ok_or("voice/config.json is not readable")?;
        let exe = crate::draw::codex_exe(&raw).ok_or("Codex executable not found")?;
        Codex::delete_thread(&exe, &self.codex_cwd(), &self.setup.voice_dir.join("codex-stderr.log"), id).await
    }

    /// Another Codex model or effort: the process starts again on the same conversation, if it ran.
    pub async fn set_codex_settings(&mut self, cfg: &Config) {
        (self.setup.cfg.codex.model, self.setup.cfg.codex.effort) = (cfg.codex.model.clone(), cfg.codex.effort.clone());
        if self.alive() {
            self.restart().await;
        }
    }
    pub fn chat_id(&self) -> String {
        self.shared.saved.lock().unwrap().id.clone()
    }


    /// Opens the chat `id` of `target` from the column of the main window, another provider's too: opening it is going
    /// on with it. It becomes the saved chat of that provider with its own model (`cfg`: the model of Claude, of
    /// Codex), and the model starts on it if it ran. The pointer of the chat left stays. A start that fails gives the
    /// chat before back. The caller waits for a running turn first (the wait or stop of the switch).
    pub async fn open_chat(&mut self, target: &str, id: &str, cfg: &Config, mode: Option<&str>) -> Result<(), SwitchError> {
        self.reset_handoff();
        let running = self.alive();
        self.stop().await;
        let (cfg_before, file_before, saved_before) =
            (self.setup.cfg.clone(), self.shared.session_file.lock().unwrap().clone(), self.shared.saved.lock().unwrap().clone());
        self.setup.cfg.brain = target.into();
        // the chat's own mode, in the one start that opens it; a start that fails brings the mode before back below
        if let Some(mode) = mode {
            self.setup.cfg.prompt = mode.into();
        }
        (self.setup.cfg.model, self.setup.cfg.codex.model) = (cfg.model.clone(), cfg.codex.model.clone());
        let file = provider_session_file(&self.setup.cfg, &self.setup.state_dir, &self.setup.cfg.prompt);
        let pointer_before = std::fs::read(&file).ok();
        let saved = Saved { id: id.into(), prompt: saved_before.prompt.clone(), cwd: None, remote: None };
        let _ = prompt::save(&file, &saved);
        *self.shared.session_file.lock().unwrap() = file.clone();
        *self.shared.saved.lock().unwrap() = saved;
        *self.shared.remote_url.lock().unwrap() = None;
        self.last_message.clear();
        self.fresh_provider_chat = false;
        if !running {
            return Ok(());
        }
        if let Err(error) = self.start().await {
            match pointer_before {
                Some(bytes) => { let _ = std::fs::write(&file, bytes); }
                None => prompt::forget(&file),
            }
            self.setup.cfg = cfg_before;
            *self.shared.session_file.lock().unwrap() = file_before;
            *self.shared.saved.lock().unwrap() = saved_before;
            let _ = self.start().await;
            return Err(SwitchError::Start(error));
        }
        Ok(())
    }

    /// Another model, effort or auto-compact window: the process starts again on the same conversation, if it ran.
    pub async fn set_claude_settings(&mut self, cfg: &Config) {
        let s = &mut self.setup.cfg;
        (s.model, s.effort, s.autocompact) = (cfg.model.clone(), cfg.effort.clone(), cfg.autocompact.clone());
        if self.alive() {
            self.restart().await;
        }
    }

    /// Starts again on the same conversation, with the packs as they are now.
    pub async fn restart(&mut self) {
        say_log("claude", "restarting");
        self.stop().await;
        if let Err(e) = self.start().await {
            say_log("claude", &e);
        }
    }

    /// The first request pays for the prompt cache; done before the first real question, not heard.
    pub async fn warm_up(&mut self) -> Result<(), String> {
        self.send(WARM_UP, true).await
    }

    /// Sends one message of mine; the answer is spoken as it streams.
    pub async fn send(&mut self, text: &str, silent: bool) -> Result<(), String> {
        self.send_input(text, silent, None, None).await
    }

    pub async fn send_tracked(&mut self, text: &str, user: &str, png_base64: Option<&str>) -> Result<(), String> {
        self.send_input(text, false, png_base64, Some(user)).await
    }

    pub async fn send_image(&mut self, text: &str, png_base64: &str) -> Result<(), String> {
        self.send_input(text, false, Some(png_base64), None).await
    }

    async fn send_input(&mut self, text: &str, silent: bool, image: Option<&str>, user: Option<&str>) -> Result<(), String> {
        if !silent {
            self.last_message = text.to_string();
        }
        if self.shared.fresh_thread.swap(false, Ordering::SeqCst) {
            // the old thread is set aside, not deleted: its pointer file goes, Codex keeps the thread
            prompt::forget(&self.shared.session_file.lock().unwrap());
            self.cancel().await;
            self.stop().await;
        }
        if !self.alive() {
            self.start().await?;
        }
        let message = user.and_then(|_| self.shared.pending_handoff.lock().unwrap().message(text));
        if let (Some(metric), Some(m)) = (self.shared.handoff_metric.as_ref(), message.as_ref()) {
            *metric.lock().unwrap() = Some((m.clone(), None));
        }
        {
            let mut t = self.shared.turn.lock().unwrap();
            *t = Turn {
                reply: new_reply(self.setup.cfg.mode_is(&self.setup.cfg.prompt, |m| m.steps), self.shared.speech_min_len, self.shared.speech_first_words, self.shared.speech_first_comma_min),
                silent,
                mute_speech: false,
                question: false,
                hint_sent: false,
                sent: Instant::now(),
                first_text: false,
                announced: false,
                used_tool: false,
                capture: user.map(|user| (user.to_owned(), String::new())),
                handoff_sent: message.is_some(),
                thought: false,
                cut: false,
            };
        }
        let _ = self.shared.idle.send(false);
        self.shared.last_turn_failed.store(false, Ordering::SeqCst);
        let claude = self.claude.as_ref().unwrap();
        let text = message.as_deref().unwrap_or(text);
        let result = match (claude, silent, image) {
            (Connector::Api(api), true, _) => api.send_without_tools(text).await,
            (_, _, Some(png)) => claude.send_image(text, png).await,
            _ => claude.send(text).await,
        };
        if result.is_err() {
            let mut turn = self.shared.turn.lock().unwrap();
            turn.capture = None;
            self.shared.pending_handoff.lock().unwrap().complete(turn.handoff_sent, false);
            self.shared.last_turn_failed.store(true, Ordering::SeqCst);
            let _ = self.shared.idle.send(true);
        }
        result
    }

    /// A turn not spoken: its whole text back, or what came within 90 s (the complaint book).
    pub async fn ask_quietly(&mut self, text: &str) -> String {
        self.shared.captured.lock().unwrap().clear();
        if let Err(e) = self.send(text, true).await {
            say_log("claude", &e);
            return String::new();
        }
        let _ = tokio::time::timeout(Duration::from_millis(self.setup.cfg.timeouts_ms.quiet_turn), self.wait_idle()).await;
        std::mem::take(&mut *self.shared.captured.lock().unwrap())
    }

    /// Waits until the model has finished its turn.
    pub async fn wait_idle(&mut self) {
        let _ = self.idle_rx.wait_for(|idle| *idle).await;
    }

    /// Whether the model is idle, for whoever wants to watch it (the icon).
    pub fn idle_watch(&self) -> watch::Receiver<bool> {
        self.idle_rx.clone()
    }

    /// Whether the model has begun to answer this turn: written text or called a tool.
    pub fn answered(&self) -> bool {
        let t = self.shared.turn.lock().unwrap();
        t.first_text || t.used_tool
    }

    /// The tokens of the conversation at the last turn, shared with the composer of the messages.
    pub fn context_tokens(&self) -> Arc<std::sync::atomic::AtomicU64> {
        self.shared.context_tokens.clone()
    }

    pub fn is_idle(&self) -> bool {
        *self.idle_rx.borrow()
    }

    /// Mutes the current turn and asks the provider to interrupt it.
    pub async fn cancel(&mut self) {
        // also after the model has finished: its clicks may still wait for their turn
        self.shared.actions.stop_tools();
        if self.is_idle() {
            return;
        }
        {
            let mut turn = self.shared.turn.lock().unwrap();
            turn.silent = true;
            turn.cut = true;
        }
        if let Some(c) = &self.claude {
            let _ = c.interrupt().await;
        }
        if tokio::time::timeout(Duration::from_millis(self.setup.cfg.timeouts_ms.interrupt), self.wait_idle()).await.is_err() {
            if matches!(self.claude, Some(Connector::Claude(_))) {
                say_log("claude", "interrupt timed out; keeping the process and its background tasks");
                return;
            }
            say_log("claude", "did not stop, restarting");
            self.stop().await;
            let _ = self.start().await;
        }
    }

    /// Frees the process. The conversation is kept: the next start continues it.
    pub async fn stop(&mut self) {
        self.shared.stopping.store(true, Ordering::SeqCst);
        self.shared.turn.lock().unwrap().silent = true;
        if let Some(c) = self.claude.take() {
            c.kill().await;
        }
        // Drain Init and Remote Control events before changing the session file.
        if let Some(mut reader) = self.reader.take() {
            if tokio::time::timeout(Duration::from_millis(self.setup.cfg.timeouts_ms.reader_drain), &mut reader).await.is_err() {
                reader.abort();
                let _ = reader.await;
            }
        }
        let _ = self.shared.idle.send(true);
    }
}

/// The reasoning gathered so far goes to the journal once, before the words that follow it.
/// The chat of this conversation as the column keys it: the running turn shows on its page (main_window::live).
fn live_key(s: &Shared) -> String {
    crate::chats::key(&s.author.lock().unwrap().0, &s.saved.lock().unwrap().id)
}

fn note_thinking(s: &Shared) {
    let text = std::mem::take(&mut *s.thinking.lock().unwrap());
    if !text.trim().is_empty() {
        crate::journal::jlog("thinking", serde_json::json!({"text": text.trim()}));
    }
}

fn provider_session_file(cfg: &Config, root: &Path, mode: &str) -> PathBuf {
    match cfg.brain.as_str() {
        "codex" => brain::codex::session_file(root, mode),
        "api" => root.join(format!("voice-session-api-{mode}.json")),
        _ => prompt::session_file(root, mode),
    }
}

async fn read_events(s: Arc<Shared>, mut rx: mpsc::UnboundedReceiver<Ev>) {
    let mut seen_model: Option<String> = None;
    while let Some(ev) = rx.recv().await {
        if s.stopping.load(Ordering::SeqCst) && !matches!(ev, Ev::Init { .. } | Ev::Control { .. }) {
            continue;
        }
        match ev {
            Ev::Init { session_id } => {
                // the buffer of this chat in its file: a restart takes it back (gap 2, decided 2026-11-27)
                s.history.lock().unwrap().attach(crate::handoff::file_for(&s.state_dir, &session_id));
                let (brain, model) = s.author.lock().unwrap().clone();
                crate::chats::remember(&s.state_dir, &brain, &session_id, Some(&model), None);
                let mut saved = s.saved.lock().unwrap();
                saved.id = session_id;
                let _ = prompt::save(&s.session_file.lock().unwrap(), &saved);
            }
            Ev::MessageStart { model } => {
                if *s.idle.borrow() {
                    // nothing was sent, yet the model speaks: a task it ran in the background has finished
                    say_log("claude", "a background task reported, answering");
                    *s.turn.lock().unwrap() = Turn {
                        reply: new_reply(s.sync_visuals.load(Ordering::SeqCst), s.speech_min_len, s.speech_first_words, s.speech_first_comma_min),
                        silent: false,
                        mute_speech: false,
                        question: false,
                        hint_sent: false,
                        sent: Instant::now(),
                        first_text: false,
                        announced: false,
                        used_tool: false,
                        capture: None,
                        handoff_sent: false,
                        thought: false,
                cut: false,
                    };
                    let _ = s.idle.send(false);
                }
                if !s.turn.lock().unwrap().silent {
                    crate::main_window::live::begin(live_key(&s));
                }
                if model.is_some() && model != seen_model {
                    say_log("model", model.as_deref().unwrap_or_default());
                    crate::journal::set_author(None, model.as_deref());
                    seen_model = model;
                }
            }
            // the reasoning of a thinking model is shown folded in the chat and never spoken
            Ev::Thinking(piece) => {
                crate::main_window::live::thinking(&live_key(&s), &piece);
                s.turn.lock().unwrap().thought = true;
                *s.quiet.lock().unwrap() = Instant::now();
                s.thinking.lock().unwrap().push_str(&piece);
            }
            Ev::Text(delta) => {
                note_thinking(&s);
                crate::ui::tool_finished(); // the model goes on: the tool it called is over
                if !s.turn.lock().unwrap().silent {
                    crate::main_window::live::text(&live_key(&s), &delta);
                }
                if let Some(memory) = &s.actions.memory {
                    memory.reply_text(&delta); // the reply a read of memory may be used in (memory.metric)
                }
                s.tool_running.store(false, Ordering::SeqCst);
                *s.quiet.lock().unwrap() = Instant::now();
                s.speaker.warm(); // after a long tool the one opened before it is stale
                let outs = {
                    let mut t = s.turn.lock().unwrap();
                    if t.silent {
                        s.captured.lock().unwrap().push_str(&delta);
                        continue;
                    }
                    if let Some((_, reply)) = &mut t.capture {
                        if reply.len() < 12_000 { reply.push_str(&delta); }
                    }
                    if !t.first_text {
                        t.first_text = true;
                        crate::ui::answer_came(); // a «Повторить» of a failure before is answered
                        crate::marks::mark("first_delta");
                        say_log("timing", &format!("first text {:.2}s after send", t.sent.elapsed().as_secs_f64()));
                    }
                    t.reply.feed(&delta, s.speaker.is_speaking())
                };
                handle(&s, outs);
            }
            // A file edit is not a pause in the talk: no filler phrase, no warm-up, nothing that could cut the explanation
            // I am giving while I write.
            Ev::ToolStart(name) if matches!(name.as_str(), "Edit" | "Write" | "MultiEdit" | "NotebookEdit") => {
                say_log("tool", &format!("{name} (ignored by the talk)"));
            }
            Ev::ToolStart(name) => {
                crate::main_window::live::tool(&live_key(&s), &name);
                s.turn.lock().unwrap().used_tool = true;
                {
                    let mut started = s.tool_started.lock().unwrap();
                    *started = (started.0 + 1, Instant::now());
                }
                s.tool_running.store(true, Ordering::SeqCst);
                s.speaker.warm(); // the connection opened at sending may be stale by the time the tool is done
                say_log("tool", &name);
                crate::journal::tool(&name);
            }
            Ev::ToolCall { name, args } => {
                crate::journal::call(&name, &args);
                if !s.turn.lock().unwrap().silent {
                    crate::ui::tool_started(&name, &args);
                }
                announce(&s, &name, &args)
            }
            Ev::ToolResult { name, result } => {
                crate::ui::tool_finished();
                crate::main_window::live::tool_done(&live_key(&s), &name, result["text"].as_str().or(result["error"].as_str()).unwrap_or_default().to_string());
                s.tool_running.store(false, Ordering::SeqCst);
                let ok = result["ok"].as_bool().unwrap_or(false);
                let path = result["path"].as_str();
                let line = result["line"].as_u64();
                let visible = {
                    let mut turn = s.turn.lock().unwrap();
                    if let Some((_, reply)) = &mut turn.capture {
                        use std::fmt::Write as _;
                        let outcome = if ok { "succeeded" } else { "failed" };
                        let _ = write!(reply, "\n[Tool outcome: {name} {outcome}");
                        if let Some(path) = path { let _ = write!(reply, " · {path}"); }
                        if let Some(line) = line { let _ = write!(reply, ":{line}"); }
                        reply.push_str("]\n");
                    }
                    !turn.silent
                };
                if visible {
                    let root = s.api_workspace.lock().unwrap();
                    crate::ui::tool_activity(&name, &result, root.as_deref());
                    if name == "remember" {
                        if let Some(memory) = &s.actions.memory {
                            // the native call gives no time of a card: none is shown (the author, 2026-12-03)
                            crate::ui::show_memory(&result, memory.dir(), None);
                        }
                    }
                }
            }
            Ev::BlockEnd => {
                note_thinking(&s);
                let outs = {
                    let mut t = s.turn.lock().unwrap();
                    if t.silent {
                        Vec::new()
                    } else {
                        t.reply.finish()
                    }
                };
                handle(&s, outs);
            }
            Ev::Usage { input_tokens } => {
                s.context_tokens.store(input_tokens, Ordering::SeqCst);
                if let Some(Some((_, counted))) = s.handoff_metric.as_ref().map(|m| m.lock().unwrap()).as_deref_mut() {
                    *counted = Some(input_tokens);
                }
            }
            Ev::TurnDone { error } => {
                crate::ui::tool_finished();
                crate::main_window::live::end(&live_key(&s));
                if let Some(fields) = s.actions.memory.as_ref().and_then(|m| m.turn_done(s.history.lock().unwrap().limits().bytes_per_token)) {
                    crate::journal::jlog("memory_metric", fields);
                }
                if let Some((context, counted)) = s.handoff_metric.as_ref().and_then(|m| m.lock().unwrap().take()) {
                    let per_token = s.history.lock().unwrap().limits().bytes_per_token;
                    crate::journal::jlog("handoff_metric", crate::handoff::metric(&context, counted, per_token));
                }
                let outs = {
                    let mut t = s.turn.lock().unwrap();
                    if let Some((user, reply)) = t.capture.take() {
                        s.history.lock().unwrap().record(&user, &reply);
                    }
                    s.pending_handoff.lock().unwrap().complete(t.handoff_sent, error.is_none());
                    if t.silent {
                        Vec::new()
                    } else {
                        t.reply.finish()
                    }
                };
                handle(&s, outs);
                s.last_turn_failed.store(error.is_some(), Ordering::SeqCst);
                let (needs_hint, only_thought) = {
                    let turn = s.turn.lock().unwrap();
                    (turn.question && !turn.hint_sent && !turn.mute_speech,
                        turn.thought && !turn.first_text && !turn.used_tool && !turn.silent && !turn.mute_speech)
                };
                if error.is_none() && only_thought {
                    note_thinking(&s);
                    say_log("claude", "the model answered with reasoning only");
                    let _ = s.events.send(TalkEvent::OnlyThought);
                }
                if error.is_none() && needs_hint {
                    let _ = s.events.send(TalkEvent::QuestionWithoutHint);
                }
                if error.as_deref() == Some(brain::codex::BROKEN_THREAD) {
                    say_log("codex", "the thread has a tool call cut before its output: the next message starts a new thread");
                    s.fresh_thread.store(true, Ordering::SeqCst);
                }
                let answered = s.turn.lock().unwrap().first_text;
                if let Some(e) = &error {
                    say_log("claude error", &e.chars().take(300).collect::<String>());
                }
                // an error inside the answer, not of the sending: the person hears it too, not silence (the trial
                // install answered every phrase with silence while Claude was not signed in, 2026-11-26); after an
                // answer it stays in the log and the journal only
                if let (true, Some(e)) = (answered, &error) {
                    crate::journal::error_after_answer(e);
                }
                let cut = std::mem::take(&mut s.turn.lock().unwrap().cut);
                if cut && error.is_some() {
                    say_log("claude", "the turn was cut by a new phrase: its error is not shown");
                }
                if let Some(e) = error_of_turn(error, answered, cut) {
                    let _ = s.events.send(TalkEvent::Error(e));
                }
                s.actions.signals.compacting.store(false, Ordering::SeqCst);
                s.tool_running.store(false, Ordering::SeqCst);
                let _ = s.idle.send(true);
            }
            Ev::Control { request_id, response } if request_id.starts_with("rc_") => {
                if let Some(url) = response["response"]["session_url"].as_str() {
                    say_log("remote", url);
                    *s.remote_url.lock().unwrap() = Some(url.to_string());
                    let mut saved = s.saved.lock().unwrap();
                    saved.remote = response["response"]["bridge_session_id"].as_str().map(String::from);
                    if !saved.id.is_empty() {
                        let _ = prompt::save(&s.session_file.lock().unwrap(), &saved);
                    }
                } else if response["subtype"] == "error" {
                    say_log("remote", &format!("not connected: {}", response["error"]));
                }
            }
            // the mode asked again after the start (ClaudeCfg::after_start) was refused: said, or writes fail silently
            Ev::Control { request_id, response } if request_id.starts_with("pm_") && response["subtype"] == "error" => {
                say_log("claude", &format!("the permission mode of the settings was refused: {}", response["error"]));
            }
            Ev::Control { .. } => {}
            Ev::Mode(mode) => {
                say_log("claude", &format!("permission mode {mode}"));
                crate::journal::jlog("permission_mode", serde_json::json!({"mode": mode}));
            }
            Ev::Compacting(on) => s.actions.signals.compacting.store(on, Ordering::SeqCst),
        }
    }
    s.actions.signals.compacting.store(false, Ordering::SeqCst);
    say_log("claude", "process ended");
    let _ = s.idle.send(true);
}

/// The error of a turn the person is told about: none when its answer came (interface-demo-task, item 10: the request
/// went through, the answer came, and the error showed all the same: Codex tells a broken thread from its stderr as
/// a second end of the turn, and a process that ends after the answer ends it once more).
fn error_to_show(error: Option<String>, answered: bool) -> Option<String> {
    error.filter(|_| !answered)
}

/// The error of a turn to show: none after an answer, none for a turn Daimo cut itself (a new phrase of mine).
fn error_of_turn(error: Option<String>, answered: bool, cut: bool) -> Option<String> {
    error_to_show(error, answered).filter(|_| !cut)
}

#[cfg(test)]
mod tests {
    /// An error that comes after the answer is not shown: the person has the answer (interface-demo-task, item 10).
    #[test]
    fn an_error_after_the_answer_is_not_shown() {
        assert_eq!(super::error_to_show(Some("Codex process ended".into()), true), None);
        assert_eq!(super::error_to_show(Some("HTTP 529: overloaded".into()), false).as_deref(), Some("HTTP 529: overloaded"));
        assert_eq!(super::error_to_show(None, false), None);
    }

    /// The demo (2026-12-02): a phrase of mine cut the running turn, the cut turn ended with an empty error, and the
    /// card «The request did not go through» came up over the next answer. A turn Daimo cut itself shows no error.
    #[test]
    fn a_turn_cut_by_a_new_phrase_shows_no_error() {
        assert_eq!(super::error_of_turn(Some(String::new()), false, true), None);
        assert_eq!(super::error_of_turn(Some("HTTP 529: overloaded".into()), false, true), None);
        assert_eq!(super::error_of_turn(Some("HTTP 529: overloaded".into()), false, false).as_deref(), Some("HTTP 529: overloaded"));
    }

    use super::*;
    use crate::actions::Roots;
    use crate::sound::Sounds;
    use voice::speaker::{EdgeSynth, Silent, Voices};

    /// The modes of a test: each `id` with the prompt `prompts/<id>.txt` of `root` and nothing else.
    fn modes_of(root: &Path, ids: &[&str]) -> crate::modes::Modes {
        let list = ids.iter().map(|id| crate::modes::Mode {
            id: id.to_string(),
            dir: root.join("prompts"),
            file: crate::modes::ModeFile {
                title: [("ru", id), ("en", id)].iter().map(|(l, t)| (l.to_string(), t.to_string())).collect(),
                base: None, prompt: format!("{id}.txt"), blocks: vec![], tools: vec![],
                live_window: false, gpu_busy: false, steps: false,
            },
        }).collect();
        crate::modes::Modes { list, errors: vec![], dirs: vec![] }
    }

    #[cfg(windows)]
    async fn claude_with_delayed_interrupt(root: &Path) -> Talk {
        let wrapper = root.join("claude.cmd");
        std::fs::write(&wrapper, "@node \"%~dp0claude.cjs\"\r\n").unwrap();
        std::fs::write(root.join("claude.cjs"), r#"
            const { appendFileSync } = require('node:fs');
            const { createInterface } = require('node:readline');
            createInterface({ input: process.stdin }).on('line', line => {
                const event = JSON.parse(line);
                if (event.request?.subtype === 'interrupt') {
                    appendFileSync('interrupts', 'interrupt\n');
                } else if (event.request) {
                    // another control request (the permission mode asked after the start): nothing to answer here
                } else if (event.message.content !== 'hold') {
                    console.log(JSON.stringify({ type: 'result', is_error: false }));
                }
            });
        "#).unwrap();
        let sounds = Arc::new(Sounds { dir: root.into(), config: root.join("config.json") });
        let speaker = Speaker::new(
            Box::new(RecordedSpeech), Box::new(|| Arc::new(Silent::default())),
            Voices { ru: String::new(), ru_spare: String::new(), en: String::new() },
            Config::default().speaker(), Box::new(|_| {}),
        );
        let (events, _) = mpsc::unbounded_channel();
        let mut cfg = Config { brain: "claude".into(), prompt: "coder".into(), ..Config::default() };
        cfg.timeouts_ms.interrupt = 25;
        // There is no prompt file in this temporary directory, so a reconnect cannot start the installed CLI.
        let mut talk = Talk::new(Setup {
            cfg, voice_dir: root.into(), state_dir: root.into(), cwd: root.into(), claude_exe: wrapper.clone(),
            actions: Arc::new(Actions::new(0, Roots::default(), sounds, root.into(), None)),
            events, keys: Arc::new(crate::secret::Fake::default()),
        }, speaker);
        let cfg = ClaudeCfg {
            exe: wrapper, model: "fixture".into(), effort: None, autocompact: None,
            permission_mode: "default".into(), system_prompt_file: root.join("unused.txt"),
            cwd: root.into(), pack_args: vec![], connectors_off: true, remote_control: false, stderr_log: None,
        };
        let (claude, rx) = Claude::start(&cfg, None, None).await.unwrap();
        talk.claude = Some(Connector::Claude(claude));
        talk.reader = Some(tokio::spawn(read_events(talk.shared.clone(), rx)));
        talk.send("hold", false).await.unwrap();
        talk
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn claude_stays_alive_when_interrupt_times_out() {
        let dir = tempfile::tempdir().unwrap();
        let mut talk = claude_with_delayed_interrupt(dir.path()).await;
        talk.cancel().await;
        assert!(talk.alive(), "interrupt timed out and killed the original Claude process");
        assert!(!talk.is_idle(), "the original turn is still in progress");
        assert!(talk.shared.turn.lock().unwrap().silent, "the interrupted voice stays muted");
        talk.stop().await;
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn claude_finishes_a_delayed_turn_after_repeated_interrupts() {
        let dir = tempfile::tempdir().unwrap();
        let mut talk = claude_with_delayed_interrupt(dir.path()).await;
        talk.cancel().await;
        talk.cancel().await;
        let provider = talk.claude.as_ref().expect("both interrupts should keep the original Claude process");
        provider.send("finish").await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), talk.wait_idle()).await.unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join("interrupts")).unwrap(), "interrupt\ninterrupt\n");
        talk.send("next turn", false).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), talk.wait_idle()).await.unwrap();
        assert!(!talk.shared.turn.lock().unwrap().silent, "the next turn can speak normally");
        talk.stop().await;
    }

    struct RecordedSpeech;
    impl voice::speaker::Synth for RecordedSpeech {
        fn synth(&self, _: voice::edge::Request) -> std::sync::mpsc::Receiver<Result<Vec<u8>,voice::edge::TtsError>> {
            let(tx,rx)=std::sync::mpsc::channel();
            tx.send(Ok(include_bytes!("../../voice/tests/fixtures/check.mp3").to_vec())).unwrap();rx
        }
    }
    struct RecordedOutput(AtomicBool);
    impl voice::speaker::Output for RecordedOutput {
        fn rate(&self)->u32 {48_000}
        fn push(&self,_:&[f32]) {self.0.store(true,Ordering::SeqCst);}
        fn queued(&self)->f64 {0.0}
        fn clear(&self) {}
    }

    /// A synth that keeps every text it was asked to say.
    struct Said(Arc<Mutex<Vec<String>>>);
    impl voice::speaker::Synth for Said {
        fn synth(&self, req: voice::edge::Request) -> std::sync::mpsc::Receiver<Result<Vec<u8>, voice::edge::TtsError>> {
            self.0.lock().unwrap().push(req.text);
            RecordedSpeech.synth(voice::edge::Request { text: String::new(), voice: String::new(), rate_percent: 0 })
        }
    }

    /// An OpenAI-compatible server on localhost that answers every request with the stream `events`.
    fn fake_api(events: Vec<serde_json::Value>) -> String {
        fake_api_recording(events, |_| {})
    }

    fn fake_api_recording(events: Vec<serde_json::Value>, record: impl Fn(&[u8]) + Send + 'static) -> String {
        use std::io::{BufRead as _, BufReader, Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" { break; }
                    if let Some(v) = line.to_lowercase().strip_prefix("content-length:") { length = v.trim().parse().unwrap(); }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                record(&body);
                let out: String = events.iter().map(|e| format!("data: {e}\n\n")).collect::<String>() + "data: [DONE]\n\n";
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
            }
        });
        url
    }

    /// One turn of an own model at `url` on «привет»: what was spoken, the talk and its events.
    async fn api_turn(url: &str, dir: &Path) -> (String, Talk, mpsc::UnboundedReceiver<TalkEvent>) {
        let root = dir.to_path_buf();
        std::fs::create_dir_all(root.join("prompts")).unwrap();
        std::fs::write(root.join("prompts/assistant.txt"), "Be brief.").unwrap();
        let mut standard: serde_json::Value = serde_json::from_str(crate::config::STANDARD).unwrap();
        standard["openai"] = serde_json::json!({"base_url": url, "model": "thinker", "tools": false, "max_history": 4, "api_key_env": "DAIMO_TEST_NO_KEY"});
        std::fs::write(root.join("config.json"), standard.to_string()).unwrap();
        let sounds = Arc::new(Sounds { dir: root.clone(), config: root.join("config.json") });
        let said = Arc::new(Mutex::new(Vec::new()));
        let speaker = Speaker::new(Box::new(Said(said.clone())), Box::new(|| Arc::new(Silent::default())),
            Voices { ru: String::new(), ru_spare: String::new(), en: String::new() }, Config::default().speaker(), Box::new(|_| {}));
        let (events, rx) = mpsc::unbounded_channel();
        let keys = Arc::new(crate::secret::Fake::with("sk-fake"));
        let mut talk = Talk::new(Setup {
            cfg: Config { brain: "api".into(), prompt: "assistant".into(), remote_control: false, packs_on: vec![], modes: modes_of(&root, &["assistant"]), ..Config::default() },
            voice_dir: root.clone(), state_dir: root.clone(), cwd: root.clone(), claude_exe: root.join("unused.exe"),
            actions: Arc::new(Actions::new(0, Roots::default(), sounds, root.clone(), None)), events, keys,
        }, speaker.clone());
        talk.send_input("привет", false, None, Some("привет")).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), talk.wait_idle()).await.expect("the turn ended");
        for _ in 0..100 {
            if !said.lock().unwrap().is_empty() && !speaker.is_speaking() { break; }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let spoken = said.lock().unwrap().join(" ");
        (spoken, talk, rx)
    }

    #[tokio::test]
    async fn chat_stream_is_visible_before_turn_done() {
        use crate::chats::Listed;
        use crate::menu::{Entry, MenuView};
        use trayui::model::Piece;

        let dir = tempfile::tempdir().unwrap();
        let url = fake_api(vec![serde_json::json!({"choices":[{"delta":{"content":"Old answer."},"finish_reason":"stop"}]})]);
        let (_, mut talk, _) = api_turn(&url, dir.path()).await;
        talk.stop().await;

        let id = talk.chat_id();
        let file = brain::api::history_file(dir.path(), &id);
        let chat = Listed {
            provider: "api", id: id.clone(), title: "Test".into(), model: "thinker".into(),
            modified: std::time::SystemTime::now(), file: file.clone(), effort: String::new(),
            parent: None, api_address: None,
        };
        let other = Listed { id: "other".into(), ..chat.clone() };
        let mut view = MenuView {
            brain: "api".into(), chat_id: id.clone(), locale: "en".into(),
            chat_list: vec![chat, other], ..Default::default()
        };
        let rows = |v: &MenuView, key: &str| crate::main_window::chats(v, &[]).into_iter()
            .find(|section| section.id == key).unwrap().rows;
        let contains = |rows: &[Entry], text: &str| rows.iter().any(|row| match row {
            Entry::Message { pieces, .. } => pieces.contains(&Piece::Text(text.into())),
            _ => false,
        });
        let key = crate::chats::key("api", &id);
        assert!(contains(&rows(&view, &key), "Old answer."));

        let (tx, rx) = mpsc::unbounded_channel();
        talk.shared.stopping.store(false, Ordering::SeqCst);
        let reader = tokio::spawn(read_events(talk.shared.clone(), rx));
        tx.send(Ev::MessageStart { model: None }).unwrap();
        tx.send(Ev::Thinking("Checking".into())).unwrap();
        tokio::task::yield_now().await;
        let thought_rows = rows(&view, &key);
        assert!(thought_rows.iter().any(|row| matches!(row, Entry::Message { chips, .. }
            if chips.iter().any(|chip| chip.full.as_deref() == Some("Checking")))),
            "the active chat must show reasoning before any answer or TurnDone: {thought_rows:?}");
        tx.send(Ev::ToolStart("search".into())).unwrap();
        tokio::task::yield_now().await;
        assert!(rows(&view, &key).iter().any(|row| matches!(row, Entry::Message { pieces, .. }
            if pieces.iter().any(|piece| matches!(piece, Piece::Card(card) if card.result.is_none())))));
        tx.send(Ev::ToolResult { name: "search".into(), result: serde_json::json!({"ok":true}) }).unwrap();
        tx.send(Ev::Text("Incoming".into())).unwrap();
        tokio::task::yield_now().await;
        assert!(contains(&rows(&view, &key), "Incoming"));
        tx.send(Ev::Text(" answer.".into())).unwrap();
        tokio::task::yield_now().await;
        assert!(contains(&rows(&view, &key), "Incoming answer."));
        assert!(!talk.is_idle(), "TurnDone is still withheld");
        view.chat_shown = Some("api:other".into());
        assert!(!contains(&rows(&view, "api:other"), "Incoming answer."));
        view.chat_shown = None;

        let mut history: Vec<serde_json::Value> = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        // as the provider writes it at the end of the turn: the question, then the answer
        history.push(serde_json::json!({"role":"user","content":"Next question"}));
        history.push(serde_json::json!({"role":"assistant","content":"Incoming answer."}));
        std::fs::write(&file, serde_json::to_vec(&history).unwrap()).unwrap();
        tx.send(Ev::TurnDone { error: None }).unwrap();
        tokio::time::timeout(Duration::from_secs(5), talk.wait_idle()).await.unwrap();
        let completed = rows(&view, &key);
        assert_eq!(completed.iter().filter(|row| contains(std::slice::from_ref(*row), "Incoming answer.")).count(), 1);
        assert!(contains(&completed, "Old answer."));
        drop(tx);
        reader.await.unwrap();
    }

    /// A thinking model over a fake stream: its `reasoning_content` and its `<think>` block are never spoken, only the
    /// words of its answer are.
    #[tokio::test]
    async fn only_the_answer_of_a_thinking_model_is_spoken() {
        let url = fake_api(vec![
            serde_json::json!({"choices":[{"delta":{"reasoning_content":"SECRET-REASONING the user greets."}}]}),
            serde_json::json!({"choices":[{"delta":{"content":"<think>SECRET-THINK in Russian</think>Привет, рад слышать."},"finish_reason":"stop"}]}),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let (spoken, mut talk, mut events) = api_turn(&url, dir.path()).await;
        assert!(spoken.contains("Привет") && spoken.contains("рад слышать"), "the answer is spoken: {spoken}");
        assert!(!spoken.contains("SECRET"), "no reasoning is spoken: {spoken}");
        assert!(talk.shared.thinking.lock().unwrap().is_empty(), "the reasoning went to the journal before the words");
        assert!(!std::iter::from_fn(|| events.try_recv().ok()).any(|e| matches!(e, TalkEvent::OnlyThought)), "it answered");
        talk.stop().await;
    }

    #[tokio::test]
    async fn a_tracked_chat_attachment_reaches_the_provider_with_its_caption() {
        use base64::Engine as _;
        let (requests, seen) = std::sync::mpsc::channel();
        let url = fake_api_recording(vec![serde_json::json!({"choices":[{"delta":{"content":"OK."},"finish_reason":"stop"}]})],
            move |body| requests.send(serde_json::from_slice::<serde_json::Value>(body).unwrap()).unwrap());
        let dir = tempfile::tempdir().unwrap();
        let (_, mut talk, _events) = api_turn(&url, dir.path()).await;
        let _ = seen.recv_timeout(Duration::from_secs(5)).unwrap();
        let png = tiny_skia::Pixmap::new(1, 1).unwrap().encode_png().unwrap();
        let encoded = base64::engine::general_purpose::STANDARD.encode(png);
        talk.send_tracked("Describe this image", "Describe this image", Some(&encoded)).await.unwrap();
        let request = seen.recv_timeout(Duration::from_secs(5)).unwrap();
        let content = &request["messages"].as_array().unwrap().last().unwrap()["content"];
        assert_eq!(content[0], serde_json::json!({"type":"text","text":"Describe this image"}));
        assert_eq!(content[1]["image_url"]["url"], format!("data:image/png;base64,{encoded}"));
        tokio::time::timeout(Duration::from_secs(10), talk.wait_idle()).await.unwrap();
        talk.stop().await;
    }

    /// Gemma 4 over Gemini (tester t-858dd2be): the reply was «<thought The user wants me to …» with no closing and no
    /// answer, and Daimo spoke the reasoning. Now nothing of it is spoken, and the session hears that the model
    /// answered with reasoning only (it says say.only_thought), not silence.
    #[tokio::test]
    async fn gemmas_thought_is_never_spoken_and_a_reply_of_only_reasoning_is_told() {
        let url = fake_api(vec![
            serde_json::json!({"choices":[{"delta":{"content":"<thou"}}]}),
            serde_json::json!({"choices":[{"delta":{"content":"ght The user wants me to try running something using the run command."}}]}),
            serde_json::json!({"choices":[{"delta":{"content":" They also expressed frustration."},"finish_reason":"stop"}]}),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let (spoken, mut talk, mut events) = api_turn(&url, dir.path()).await;
        assert!(!spoken.contains("The user") && !spoken.contains("thought"), "no reasoning is spoken: {spoken}");
        let got: Vec<TalkEvent> = std::iter::from_fn(|| events.try_recv().ok()).collect();
        assert!(got.iter().any(|e| matches!(e, TalkEvent::OnlyThought)), "the person is told, not left in silence");
        talk.stop().await;
    }

    #[test]
    fn the_first_action_of_a_turn_is_said_at_once_by_its_kind() {
        let phrases = std::collections::HashMap::from([
            ("start_search".to_string(), vec!["Ищу по файлам.".to_string(), "Сейчас поищу.".to_string()]),
            ("start_read".to_string(), vec!["Смотрю {file}.".to_string()]),
            ("start_web".to_string(), vec!["Ищу в интернете.".to_string()]),
        ]);
        let waiting = voice::filler::Waiting { tick_ms: 1, after_ms: 0, every_ms: 0, phrases };
        let say = |name: &str, args: serde_json::Value, last: Option<usize>| {
            announcement(&waiting, name, &args, 0, last).map(|(key, _, text)| (key, text))
        };
        assert_eq!(say("Grep", serde_json::json!({}), None), Some(("start_search".into(), "Ищу по файлам.".into())));
        assert_eq!(say("Grep", serde_json::json!({}), Some(0)), Some(("start_search".into(), "Сейчас поищу.".into())));
        assert_eq!(
            say("Read", serde_json::json!({"file_path": "C:/x/offload_policy.py"}), None),
            Some(("start_read".into(), "Смотрю offload policy.".into()))
        );
        assert_eq!(say("webSearch", serde_json::json!({"query": "wan"}), None), Some(("start_web".into(), "Ищу в интернете.".into())));
        assert_eq!(say("Edit", serde_json::json!({}), None), None, "an edit is not announced");
        assert_eq!(say("Bash", serde_json::json!({"command": "cargo test"}), None), None, "a kind without phrases is silent");
    }

    #[test]
    fn a_window_opening_is_named_by_its_application_project_and_file() {
        let phrases = std::collections::HashMap::from([("open_cursor".to_string(), vec!["Открываю {file} в {project}.".to_string()])]);
        let waiting = voice::filler::Waiting { tick_ms: 1, after_ms: 0, every_ms: 0, phrases };
        let goto = Action::Goto("cursor | C:/ML/wan-dit-lab | src/offload_policy.py:36".into());
        let mut f = filler_for(&waiting, &goto).expect("a goto has its phrases");
        assert_eq!(f.due(Duration::ZERO, 0).as_deref(), Some("Открываю offload policy в wan dit lab."));
        assert!(filler_for(&waiting, &Action::Invalid("x".into())).is_none());
    }

    /// What Daimo says by itself is in the language of the interface, and follows it when it changes (2026-12-04:
    /// «Сейчас поищу» with English chosen).
    #[test]
    fn the_phrases_said_by_itself_follow_the_language_of_the_interface() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::copy(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/wait_phrases.json"), root.join("wait_phrases.json")).unwrap();
        let sounds = Arc::new(Sounds { dir: root.clone(), config: root.join("config.json") });
        let speaker = Speaker::new(Box::new(RecordedSpeech), Box::new(|| Arc::new(Silent::default())),
            Voices { ru: String::new(), ru_spare: String::new(), en: String::new() }, Config::default().speaker(), Box::new(|_| {}));
        let (events, _events_rx) = mpsc::unbounded_channel();
        let mut talk = Talk::new(Setup {
            cfg: Config { locale: "ru".into(), ..Config::default() },
            voice_dir: root.clone(), state_dir: root.clone(), cwd: root.clone(), claude_exe: root.join("unused.exe"),
            actions: Arc::new(Actions::new(0, Roots::default(), sounds, root.clone(), None)), events,
            keys: Arc::new(crate::secret::Fake::default()),
        }, speaker);
        let search = |talk: &Talk| {
            let waiting = talk.shared.waiting.lock().unwrap().clone().expect("the phrases");
            announcement(&waiting, "Grep", &serde_json::json!({}), 0, None).map(|(_, _, text)| text).unwrap()
        };
        assert!(search(&talk).chars().any(|c| ('а'..='я').contains(&c.to_ascii_lowercase())), "{}", search(&talk));
        talk.set_locale("en");
        assert!(search(&talk).is_ascii(), "{}", search(&talk));
    }

    /// 2026-12-13: a tool switched off on the tab of the tools stayed with the model until Daimo started again: the
    /// talk kept the list it was started with. The next start of the model takes the list as it stands now.
    #[tokio::test]
    async fn a_tool_switched_off_is_off_at_the_next_start_of_the_model() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let sounds = Arc::new(Sounds { dir: root.clone(), config: root.join("config.json") });
        let actions = Arc::new(Actions::new(0, Roots::default(), sounds, root.clone(), None));
        let speaker = Speaker::new(Box::new(RecordedSpeech), Box::new(|| Arc::new(Silent::default())),
            Voices { ru: String::new(), ru_spare: String::new(), en: String::new() }, Config::default().speaker(), Box::new(|_| {}));
        let (events, _) = mpsc::unbounded_channel();
        let cfg = Config { brain: "claude".into(), ..Config::default() };
        let mut talk = Talk::new(Setup { cfg, voice_dir: root.clone(), state_dir: root.clone(), cwd: root.clone(),
            claude_exe: root.join("unused.exe"), actions: actions.clone(), events, keys: Arc::new(crate::secret::Fake::default()) }, speaker);
        talk.set_daimo_tools([("claude".to_string(), true)].into(), [("claude".to_string(), vec!["click".to_string()])].into());
        // no prompt file in this folder: the start stops before any model is run, after the tools are set
        let _ = talk.start().await;
        assert!(actions.tools_on.load(Ordering::SeqCst));
        assert_eq!(*actions.tools_off.lock().unwrap(), ["click"]);
    }

    #[tokio::test]
    async fn streamed_command_waits_for_plugin_ready_before_its_recorded_speech() {
        let dir=tempfile::tempdir().unwrap();let root=dir.path().to_path_buf();
        std::fs::create_dir(root.join("proj")).unwrap();let file=root.join("proj/example.py");std::fs::write(&file,"x = 1\n").unwrap();
        std::fs::write(root.join("active.json"),serde_json::json!({"path":file}).to_string()).unwrap();
        let sounds=Arc::new(Sounds{dir:root.clone(),config:root.join("config.json")});
        let timeouts = crate::config::Timeouts { speech_hold: 25, ready: 1500, opening: 1500, ..Config::default().timeouts_ms };
        let actions=Arc::new(Actions::new(0,Roots{allowed:vec![root.clone()],..Roots::default()},sounds,root.clone(),None).with_timeouts(&timeouts));
        let output=Arc::new(RecordedOutput(AtomicBool::new(false)));let out=output.clone();
        let speaker=Speaker::new(Box::new(RecordedSpeech),Box::new(move||out.clone()),
            Voices{ru:"unused".into(),ru_spare:"unused".into(),en:"unused".into()},crate::config::Config{rate_percent:70,..Config::default()}.speaker(),Box::new(|_|{}));
        let(events,_)=mpsc::unbounded_channel();
        let talk=Talk::new(Setup{cfg:Config::default(),voice_dir:root.clone(),state_dir:root.clone(),cwd:root.clone(),
            claude_exe:root.join("unused.exe"),actions,events,keys:Arc::new(crate::secret::Fake::default())},speaker.clone());
        let mut reply=Reply::new();
        let mut commands=reply.feed(&format!("[[goto: cursor | {} | example.py:1]] Here is the code. ",root.join("proj").display()),false);
        commands.extend(reply.finish());handle(&talk.shared,commands);
        let start=Instant::now();let message=root.join("cursor-goto.json");
        while !message.exists() && start.elapsed()<Duration::from_secs(3) {std::thread::sleep(Duration::from_millis(1));}
        assert!(message.exists(),"command reached the plugin transport");
        assert!(!output.0.load(Ordering::SeqCst),"no explanation before the viewer is ready");
        let request:serde_json::Value=serde_json::from_slice(&std::fs::read(message).unwrap()).unwrap();
        let id=request["requestId"].as_str().unwrap();
        std::fs::write(root.join(format!("command-event-{id}.json")),serde_json::json!({"id":id,"source":"cursor","status":"opening"}).to_string()).unwrap();
        std::thread::sleep(Duration::from_millis(180));
        assert!(!output.0.load(Ordering::SeqCst), "opening must hold audio even past the diagnostics threshold");
        std::fs::write(root.join(format!("command-event-{id}.json")),serde_json::json!({"id":id,"source":"cursor","status":"ready"}).to_string()).unwrap();
        while speaker.is_speaking() && start.elapsed()<Duration::from_secs(3) {std::thread::sleep(Duration::from_millis(1));}
        assert!(!speaker.is_speaking());assert!(output.0.load(Ordering::SeqCst),"the same streamed explanation now plays");
    }

    #[tokio::test]
    async fn switching_provider_while_muted_preserves_both_saved_chats() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let sounds = Arc::new(Sounds { dir: root.clone(), config: root.join("config.json") });
        let speaker = Speaker::new(
            Box::new(EdgeSynth::new(tokio::runtime::Handle::current(), crate::config::Config::default().edge())),
            Box::new(|| Arc::new(Silent::default())),
            Voices { ru: String::new(), ru_spare: String::new(), en: String::new() },
            crate::config::Config { rate_percent: 0, ..crate::config::Config::default() }.speaker(),
            Box::new(|_| {}),
        );
        let (events, _rx) = mpsc::unbounded_channel();
        let mut talk = Talk::new(
            Setup {
                cfg: Config { brain: "claude".into(), prompt: "tutor".into(), ..Config::default() },
                voice_dir: root.clone(),
                state_dir: root.clone(),
                cwd: root.clone(),
                claude_exe: root.join("unused.exe"),
                actions: Arc::new(Actions::new(0, Roots::default(), sounds, root.clone(), None)),
                events,
                keys: Arc::new(crate::secret::Fake::default()),
            },
            speaker,
        );
        let claude = root.join("voice-session.json");
        let codex = root.join("voice-session-codex-tutor.json");
        for (path, id) in [(&claude, "claude-last"), (&codex, "codex-last")] {
            prompt::save(path, &Saved { id: id.into(), prompt: "old".into(), cwd: None, remote: None }).unwrap();
        }
        for (brain, path, id) in [("codex", &codex, "codex-last"), ("claude", &claude, "claude-last")] {
            talk.set_brain(brain, false).await.unwrap();
            let active = talk.shared.session_file.lock().unwrap();
            assert_eq!(&*active, path);
            assert_eq!(prompt::load(&active, "new").unwrap().id, id);
        }
        assert!(!talk.alive());
    }

    /// A chat of the column opened: it becomes the saved chat of its provider, with its own model, and the pointer of
    /// the chat left stays as it was. Opening a chat of the own model while it runs starts it on that chat at once.
    #[tokio::test]
    async fn opening_a_chat_of_the_column_goes_on_with_it_in_its_provider_and_model() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let mut standard: serde_json::Value = serde_json::from_str(crate::config::STANDARD).unwrap();
        standard["openai"] = serde_json::json!({"base_url": "http://127.0.0.1:9/v1", "model": "fake", "tools": false, "max_history": 40, "api_key_env": "DAIMO_TEST_NO_KEY"});
        std::fs::write(root.join("config.json"), standard.to_string()).unwrap();
        std::fs::create_dir_all(root.join("prompts")).unwrap();
        std::fs::write(root.join("prompts/assistant.txt"), "You are Daimo.").unwrap();
        let sounds = Arc::new(Sounds { dir: root.clone(), config: root.join("config.json") });
        let speaker = Speaker::new(Box::new(RecordedSpeech), Box::new(|| Arc::new(Silent::default())),
            Voices { ru: String::new(), ru_spare: String::new(), en: String::new() }, Config::default().speaker(), Box::new(|_| {}));
        let (events, _rx) = mpsc::unbounded_channel();
        let mut talk = Talk::new(Setup {
            cfg: Config { brain: "claude".into(), prompt: "assistant".into(), remote_control: false, packs_on: vec![], modes: modes_of(&root, &["assistant"]), ..Config::default() },
            voice_dir: root.clone(), state_dir: root.clone(), cwd: root.clone(), claude_exe: root.join("unused.exe"),
            actions: Arc::new(Actions::new(0, Roots::default(), sounds, root.clone(), None)), events,
            keys: Arc::new(crate::secret::Fake::default()),
        }, speaker);
        let claude = prompt::session_file(&root, "assistant");
        prompt::save(&claude, &Saved { id: "claude-last".into(), prompt: "p".into(), cwd: None, remote: None }).unwrap();
        let mut cfg = Config::default();
        cfg.codex.model = Some("gpt-6.1".into());
        talk.open_chat("codex", "codex-b", &cfg, None).await.unwrap();
        assert_eq!(talk.mode(), "assistant", "no mode of its own: the mode stays");
        assert_eq!(talk.setup.cfg.brain, "codex");
        assert_eq!(talk.setup.cfg.codex.model.as_deref(), Some("gpt-6.1"), "the chat's own model");
        assert_eq!(talk.chat_id(), "codex-b");
        assert_eq!(prompt::load_codex(&brain::codex::session_file(&root, "assistant")).unwrap().id, "codex-b");
        assert_eq!(prompt::load_codex(&claude).unwrap().id, "claude-last", "the chat left keeps its pointer");
        assert!(!talk.alive(), "muted: nothing started");
        // 2026-12-14: a chat last talked in as Socrates goes on as Socrates, in the same start that opens it
        talk.open_chat("codex", "codex-b", &cfg, Some("tutor")).await.unwrap();
        assert_eq!((talk.mode(), talk.chat_id().as_str()), ("tutor", "codex-b"));
        talk.open_chat("codex", "codex-b", &cfg, Some("assistant")).await.unwrap();

        std::fs::write(brain::api::history_file(&root, "api-a"), r#"[{"role":"user","content":"hi"}]"#).unwrap();
        talk.open_chat("api", "api-old", &cfg, None).await.unwrap();
        talk.start().await.unwrap();
        assert!(talk.alive());
        talk.open_chat("api", "api-a", &cfg, None).await.unwrap();
        assert!(talk.alive(), "it ran: it runs again, on the chat opened");
        let deadline = Instant::now() + Duration::from_secs(5);
        while crate::chats::known(&root, "api", "api-a").is_none() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(talk.chat_id(), "api-a");
        assert_eq!(crate::chats::known(&root, "api", "api-a").map(|k| k.provider), Some("api".to_string()), "the chat is noted on Daimo's side");
        talk.stop().await;
    }

    /// Gap 5 (decided 2026-11-27): the switches of chat against a local fake server in the format of OpenAI as the second
    /// model, no live model. A new chat with the recent messages, with a compact, the continuation, a retry after an
    /// error, two switches in a row and a refused switch: the context reaches the model once, in the first turn that
    /// succeeds, and a refused switch keeps no context of its own.
    #[tokio::test]
    async fn every_switch_of_chat_delivers_its_context_once_to_a_fake_server() {
        use std::io::{BufRead as _, BufReader, Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let (seen_tx, seen) = std::sync::mpsc::channel::<String>();
        let fail_next = Arc::new(AtomicBool::new(false));
        let failing = fail_next.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" { break; }
                    if let Some(v) = line.to_lowercase().strip_prefix("content-length:") { length = v.trim().parse().unwrap(); }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
                let last = body["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap_or_default().to_string();
                let _ = seen_tx.send(last);
                if failing.swap(false, Ordering::SeqCst) {
                    let _ = write!(stream, "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    continue;
                }
                let out = format!("data: {}\n\ndata: [DONE]\n\n", serde_json::json!({"choices":[{"delta":{"content":"Ok."},"finish_reason":"stop"}]}));
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir_all(root.join("prompts")).unwrap();
        std::fs::write(root.join("prompts/assistant.txt"), "Be brief.").unwrap();
        let mut standard: serde_json::Value = serde_json::from_str(crate::config::STANDARD).unwrap();
        standard["openai"] = serde_json::json!({"base_url": url, "model": "fake", "tools": false, "max_history": 4, "api_key_env": "DAIMO_TEST_NO_KEY"});
        let write_config = |c: &serde_json::Value| std::fs::write(root.join("config.json"), c.to_string()).unwrap();
        write_config(&standard);
        let sounds = Arc::new(Sounds { dir: root.clone(), config: root.join("config.json") });
        let speaker = Speaker::new(Box::new(RecordedSpeech), Box::new(|| Arc::new(Silent::default())),
            Voices { ru: String::new(), ru_spare: String::new(), en: String::new() }, Config::default().speaker(), Box::new(|_| {}));
        let (events, _rx) = mpsc::unbounded_channel();
        // the key of the own model from a fake store: a test never reads the person's Credential Manager
        let keys = Arc::new(crate::secret::Fake::with("sk-fake"));
        let mut talk = Talk::new(Setup {
            cfg: Config { brain: "api".into(), prompt: "assistant".into(), remote_control: false, packs_on: vec![], modes: modes_of(&root, &["assistant"]), ..Config::default() },
            voice_dir: root.clone(), state_dir: root.clone(), cwd: root.clone(), claude_exe: root.join("unused.exe"),
            actions: Arc::new(Actions::new(0, Roots::default(), sounds, root.clone(), None)), events, keys: keys.clone(),
        }, speaker);
        async fn ask(talk: &mut Talk, seen: &std::sync::mpsc::Receiver<String>, text: &str) -> String {
            talk.send_input(text, true, None, Some(text)).await.unwrap();
            tokio::time::timeout(Duration::from_secs(10), talk.wait_idle()).await.expect("the turn ended");
            seen.recv_timeout(Duration::from_secs(5)).expect("the server got the turn")
        }
        use crate::handoff::Choice;
        // a new chat with the recent messages: once, then not again
        talk.shared.history.lock().unwrap().record("the word is SENTINEL-A", "noted");
        talk.switch_chat("api", Choice::Recent, 256, true).await.unwrap();
        let first = ask(&mut talk, &seen, "go on").await;
        assert!(first.contains("[Earlier Daimo conversation") && first.contains("SENTINEL-A"), "{first}");
        assert_eq!(ask(&mut talk, &seen, "and now").await, "and now", "delivered once");
        // a new chat with the compact made before: its summary goes with the fresh replies
        talk.shared.history.lock().unwrap().save_compact("SUMMARY-B".into());
        talk.switch_chat("api", Choice::Compact, 256, false).await.unwrap();
        assert!(ask(&mut talk, &seen, "compact").await.contains("SUMMARY-B"));
        assert_eq!(ask(&mut talk, &seen, "after").await, "after");
        // the continuation of the previous chat, the context once
        talk.switch_chat("api", Choice::Continue, 256, false).await.unwrap();
        assert!(ask(&mut talk, &seen, "continue").await.contains("SUMMARY-B"));
        assert_eq!(ask(&mut talk, &seen, "then").await, "then");
        // a retry after an error: the failed turn does not use the context up
        talk.switch_chat("api", Choice::Recent, 256, true).await.unwrap();
        fail_next.store(true, Ordering::SeqCst);
        assert!(ask(&mut talk, &seen, "fails").await.contains("[Earlier Daimo conversation"));
        assert!(ask(&mut talk, &seen, "retry").await.contains("[Earlier Daimo conversation"), "the retry carries it again");
        assert_eq!(ask(&mut talk, &seen, "done").await, "done");
        // two switches in a row: the second context replaces the first, and goes once
        talk.shared.history.lock().unwrap().save_compact("SUMMARY-E".into());
        talk.switch_chat("api", Choice::Recent, 256, true).await.unwrap();
        talk.switch_chat("api", Choice::Compact, 256, false).await.unwrap();
        let both = ask(&mut talk, &seen, "twice").await;
        assert!(both.contains("SUMMARY-E") && both.matches("[Earlier Daimo conversation").count() == 1, "{both}");
        assert_eq!(ask(&mut talk, &seen, "once").await, "once");
        // a refused switch (its model does not start): the previous chat stays and no context waits
        let mut broken = standard.clone();
        broken["openai"].as_object_mut().unwrap().remove("model");
        write_config(&broken);
        assert!(matches!(talk.switch_chat("api", Choice::Recent, 256, true).await, Err(SwitchError::Start(_))));
        assert!(talk.shared.pending_handoff.lock().unwrap().message("x").is_none(), "nothing waits after a refusal");
        write_config(&standard);
        assert_eq!(ask(&mut talk, &seen, "still here").await, "still here");
        // a branch from the picker of a chat (docs/daimo-chat-branching-research.md): a new chat of the new type with
        // the history of its parent once; the chat before keeps its own id
        let before = talk.chat_id();
        talk.branch("api", &Config::default(), "User: the word is SENTINEL-F".into()).await.unwrap();
        let first = ask(&mut talk, &seen, "branch").await;
        assert!(first.contains("another model held it") && first.contains("SENTINEL-F") && first.ends_with("branch"), "{first}");
        assert_ne!(talk.chat_id(), before, "a new chat");
        assert_eq!(ask(&mut talk, &seen, "next").await, "next", "delivered once");
        talk.stop().await;
        assert!(keys.reads() > 0, "the key was asked of the store the test gave");
    }

    /// The same scripted turns against a fake server in the format of OpenAI, twice: every component of the settings
    /// described in the prompt («everything»), and only the component lines with `[[set: COMPONENT]]` asked when a
    /// setting is needed («on request»). The bytes of every request and their tokens by the estimate of the handoff
    /// metric (handoff::metric, handoff_bytes_per_token). Printed with --nocapture for the plan.
    #[tokio::test]
    async fn settings_on_request_against_everything_in_the_prompt() {
        let v = crate::menu::MenuView {
            brain: "api".into(), api_model: "fake".into(), mode: "assistant".into(), modes: vec![("tutor".into(), "Сократ".into()), ("assistant".into(), "Ассистент".into())],
            api_models: ["fake", "fake-large"].iter().map(|id| crate::own_model::Probed { id: id.to_string(), tools: true, why: None }).collect(),
            stt: "parakeet".into(), tts: "eugene".into(), volume: 40, volume_range: (0, 200), rate: 50, rate_range: (-50, 100),
            chunking: "sentences".into(), locale: "en".into(), ..Default::default()
        };
        let turns = ["hello", "what is RoPE", "speak louder", "thanks", "use a stronger model", "bye"];
        let a = scripted_settings_run(&v, true, &turns).await;
        let b = scripted_settings_run(&v, false, &turns).await;
        let tokens = |bytes: &[usize]| bytes.iter().map(|n| crate::handoff::metric(&"x".repeat(*n), None, Config::default().handoff_bytes_per_token)["estimated_tokens"].as_u64().unwrap()).sum::<u64>();
        eprintln!("| variant | requests | first request, bytes | bytes | tokens |\n|---|---|---|---|---|");
        for (name, run) in [("everything in the prompt", &a), ("on request", &b)] {
            eprintln!("| {name} | {} | {} | {} | {} |", run.len(), run[0], run.iter().sum::<usize>(), tokens(run));
        }
        assert_eq!((a.len(), b.len()), (turns.len(), turns.len() + 2), "on request: one more request for each of the two settings");
        assert!(a[0] > b[0], "the first request of «on request» is shorter: {} against {}", b[0], a[0]);
    }

    /// One run of the scripted turns: the bytes of each request the fake server got. The server answers a setting at
    /// once when the prompt describes it, else asks for its component first, and the test returns what
    /// `[[set: COMPONENT]]` returns, as the session does.
    async fn scripted_settings_run(v: &crate::menu::MenuView, everything: bool, turns: &[&str]) -> Vec<usize> {
        use std::io::{BufRead as _, BufReader, Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let (sizes_tx, sizes) = std::sync::mpsc::channel::<usize>();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" { break; }
                    if let Some(n) = line.to_lowercase().strip_prefix("content-length:") { length = n.trim().parse().unwrap(); }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let _ = sizes_tx.send(body.len());
                let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
                let messages = body["messages"].as_array().unwrap();
                let described = messages[0]["content"].as_str().unwrap_or_default().contains("[Settings of mouth");
                let last = messages.last().unwrap()["content"].as_str().unwrap_or_default();
                let reply = if last.contains("louder") || last.starts_with("[Settings of mouth") {
                    if described || last.starts_with("[Settings") { "[[set: volume_percent = 150]] Louder." } else { "[[set: mouth]]" }
                } else if last.contains("stronger") || last.starts_with("[Settings of assistant") {
                    if described || last.starts_with("[Settings") { "[[set: model = fake-large]] Switched." } else { "[[set: assistant]]" }
                } else {
                    "Ok."
                };
                let out = format!("data: {}\n\ndata: [DONE]\n\n", serde_json::json!({"choices":[{"delta":{"content":reply},"finish_reason":"stop"}]}));
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir_all(root.join("prompts")).unwrap();
        let real = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/prompts/assistant.txt")).unwrap();
        let prompt = if everything { format!("{real}\n\n{}", crate::settings::describe_all(v)) } else { real };
        std::fs::write(root.join("prompts/assistant.txt"), prompt).unwrap();
        let mut standard: serde_json::Value = serde_json::from_str(crate::config::STANDARD).unwrap();
        standard["openai"] = serde_json::json!({"base_url": url, "model": "fake", "tools": false, "max_history": 40, "api_key_env": "DAIMO_TEST_NO_KEY"});
        std::fs::write(root.join("config.json"), standard.to_string()).unwrap();
        let sounds = Arc::new(Sounds { dir: root.clone(), config: root.join("config.json") });
        let speaker = Speaker::new(Box::new(RecordedSpeech), Box::new(|| Arc::new(Silent::default())),
            Voices { ru: String::new(), ru_spare: String::new(), en: String::new() }, Config::default().speaker(), Box::new(|_| {}));
        let (events, mut events_rx) = mpsc::unbounded_channel();
        let mut talk = Talk::new(Setup {
            cfg: Config { brain: "api".into(), prompt: "assistant".into(), remote_control: false, packs_on: vec![], modes: modes_of(&root, &["assistant"]), locale: "en".into(), ..Config::default() },
            voice_dir: root.clone(), state_dir: root.clone(), cwd: root.clone(), claude_exe: root.join("unused.exe"),
            actions: Arc::new(Actions::new(0, Roots::default(), sounds, root.clone(), None)), events,
            keys: Arc::new(crate::secret::Fake::default()),
        }, speaker);
        let mut got = Vec::new();
        for turn in turns {
            let mut text = turn.to_string();
            loop {
                talk.send_input(&text, false, None, Some(&text)).await.unwrap();
                tokio::time::timeout(Duration::from_secs(10), talk.wait_idle()).await.expect("the turn ended");
                got.push(sizes.recv_timeout(Duration::from_secs(5)).expect("the server got the turn"));
                let mut asked = None;
                while let Ok(event) = events_rx.try_recv() {
                    if let TalkEvent::Set { key, value, .. } = event {
                        if value.is_empty() {
                            asked = crate::settings::describe(&key, v);
                        }
                    }
                }
                match asked {
                    Some(description) => text = description,
                    None => break,
                }
            }
        }
        talk.stop().await;
        got
    }

    #[tokio::test]
    #[ignore = "starts the signed-in Claude CLI and sends one synthetic request"]
    async fn a_new_real_claude_chat_receives_the_source_context_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let sounds = Arc::new(Sounds { dir: root.clone(), config: root.join("config.json") });
        let speaker = Speaker::new(
            Box::new(RecordedSpeech),
            Box::new(|| Arc::new(Silent::default())),
            Voices { ru: String::new(), ru_spare: String::new(), en: String::new() },
            Config::default().speaker(),
            Box::new(|_| {}),
        );
        let (events, _rx) = mpsc::unbounded_channel();
        let mut talk = Talk::new(Setup {
            cfg: Config { brain: "api".into(), prompt: "assistant".into(), remote_control: false, packs_on: vec![], modes: modes_of(&root, &["assistant"]), ..Config::default() },
            voice_dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice"),
            state_dir: root.clone(),
            cwd: root.clone(),
            claude_exe: crate::find_claude().expect("Claude Code is installed"),
            actions: Arc::new(Actions::new(0, Roots::default(), sounds, root.clone(), None)),
            events,
            keys: Arc::new(crate::secret::Fake::default()),
        }, speaker);
        let sentinel = "DAIMO-HANDOFF-9C271";
        talk.shared.history.lock().unwrap().record(
            &format!("The synthetic handoff identifier is {sentinel}."),
            "The identifier is set.",
        );
        talk.switch_chat("claude", crate::handoff::Choice::Recent, 256, true).await.unwrap();
        let ask = "What was the synthetic handoff identifier? Reply with it verbatim, without running tools.";
        talk.send_input(ask, true, None, Some(ask)).await.unwrap();
        let result = tokio::time::timeout(Duration::from_secs(50), talk.wait_idle()).await;
        let reply = std::mem::take(&mut *talk.shared.captured.lock().unwrap());
        let pending = talk.shared.pending_handoff.lock().unwrap().message("next").is_some();
        talk.stop().await;
        assert!(result.is_ok(), "Claude did not finish in time");
        assert!(reply.contains(sentinel), "Claude missed the handoff: {reply}");
        assert!(!pending, "the successful turn should consume the handoff");
    }
}

/// Says at once what the turn has begun to do, when it begins with an action and not with words: «Ищу по файлам»,
/// «Ищу в интернете», «Смотрю block». Without it I wait in silence and do not know whether I was heard. The
/// phrases are voice/wait_phrases.json "start_<kind>" (crate::doing), one at random, not the one said last.
fn announce(s: &Shared, name: &str, args: &serde_json::Value) {
    {
        let t = s.turn.lock().unwrap();
        if t.silent || t.first_text || t.announced {
            return;
        }
    }
    let Some(waiting) = s.waiting.lock().unwrap().clone() else { return };
    let Some(kind) = crate::doing::kind(name, args) else { return };
    let mut last = s.last_phrase.lock().unwrap();
    let said_last = last.get(kind.key()).copied();
    let Some((key, i, text)) = announcement(&waiting, name, args, voice::filler::seed(), said_last) else { return };
    s.turn.lock().unwrap().announced = true;
    last.insert(kind.key().to_string(), i);
    drop(last);
    say_log("doing", &format!("{key}: {text}"));
    s.speaker.say(&text, vec![]);
}

/// The phrase for a tool call: its key in wait_phrases.json, which of the list, and the text with {file} named.
fn announcement(
    waiting: &voice::filler::Waiting,
    name: &str,
    args: &serde_json::Value,
    seed: u64,
    last: Option<usize>,
) -> Option<(String, usize, String)> {
    let kind = crate::doing::kind(name, args).filter(|k| k.spoken())?;
    let key = format!("start_{}", kind.key());
    let (i, text) = crate::doing::phrase(waiting.phrases.get(&key)?, seed, last)?;
    let file = ["file_path", "path", "notebook_path"].iter().find_map(|k| args[k].as_str()).unwrap_or_default();
    let stem = Path::new(file).file_stem().and_then(|x| x.to_str()).unwrap_or_default();
    let what: String = stem.replace(['_', '-', '.'], " ").split_whitespace().collect::<Vec<_>>().join(" ");
    let text = if what.is_empty() && text.contains("{file}") { None } else { Some(text.replace("{file}", &what)) }?;
    Some((key, i, text))
}

/// While a turn runs and nothing is heard, the tutor says by itself that it thinks or runs a command
/// (voice/wait_phrases.json): the first phrase after a silence of `after_ms`, the next every `every_ms`.
fn fill_silences(shared: std::sync::Weak<Shared>) {
    std::thread::spawn(move || {
        let mut filler: Option<voice::filler::Filler> = None;
        loop {
            let Some(s) = shared.upgrade() else { return };
            let Some(waiting) = s.waiting.lock().unwrap().clone() else { return };
            let tick = Duration::from_millis(waiting.tick_ms.max(1));
            let busy = !*s.idle.borrow() && !s.turn.lock().unwrap().silent;
            if !busy || s.speaker.is_speaking() {
                if !busy {
                    filler = None;
                }
                *s.quiet.lock().unwrap() = Instant::now();
            } else {
                let action = if s.tool_running.load(Ordering::SeqCst) { "command" } else { "think" };
                if filler.as_ref().is_none_or(|f| f.action() != action) {
                    filler = Some(voice::filler::Filler::new(waiting, action, vec![]));
                }
                let quiet = s.quiet.lock().unwrap().elapsed();
                if let Some(phrase) = filler.as_mut().and_then(|f| f.due(quiet, voice::filler::seed())) {
                    say_log("filler", &phrase);
                    s.speaker.say(&phrase, vec![]);
                    *s.quiet.lock().unwrap() = Instant::now();
                }
            }
            drop(s);
            std::thread::sleep(tick);
        }
    });
}

/// The phrases said while a window opens for a marker: by its application, naming the project and the file.
fn opening_filler(s: &Shared, action: &Action) -> Option<voice::filler::Filler> {
    filler_for(s.waiting.lock().unwrap().as_ref()?, action)
}

fn filler_for(waiting: &voice::filler::Waiting, action: &Action) -> Option<voice::filler::Filler> {
    let waiting = waiting.clone();
    let Action::Goto(arg) = action else { return None };
    let t = crate::places::split_target(arg).ok()?;
    let kind = match t.app {
        crate::places::App::Browser(_) => "open_brave",
        crate::places::App::Obsidian => "open_obsidian",
        crate::places::App::Cursor => "open_cursor",
    };
    let name = |p: &str| Path::new(p.trim()).file_stem().map(|n| n.to_string_lossy().replace(['_', '-'], " ")).unwrap_or_default();
    let file = t.target.split([':', '#']).next().filter(|f| f.trim() != ".").map(name).unwrap_or_default();
    let project = t.project.as_deref().map(name).unwrap_or_default();
    Some(voice::filler::Filler::new(waiting, kind, vec![("project", project), ("file", file)]))
}

/// The tools of Daimo written by the model run in their order on one thread: the next starts when the one before it
/// is done (the index line of memory before the file it names).
type ToolCall = (Arc<Actions>, Action, Speaker, bool, Arc<AtomicBool>);

fn tool_line() -> std::sync::mpsc::Sender<ToolCall> {
    static LINE: std::sync::OnceLock<Mutex<std::sync::mpsc::Sender<ToolCall>>> = std::sync::OnceLock::new();
    LINE.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<ToolCall>();
        std::thread::spawn(move || {
            // played: the tool belongs to a kept step played by its button (Actions::played); stop: its answer was cut
            for (actions, action, speaker, played, stop) in rx {
                actions.played.store(played, Ordering::SeqCst);
                let said = actions.run_tool(&action, speaker.is_speaking(), stop);
                actions.played.store(false, Ordering::SeqCst);
                actions.tools_running.fetch_sub(1, Ordering::SeqCst);
                if let Err(say) = said {
                    speaker.say(&say, vec![]);
                }
            }
        });
        Mutex::new(tx)
    }).lock().unwrap().clone()
}

fn handle(s: &Arc<Shared>, outs: Vec<Out>) {
    handle_as(s, outs, false)
}

/// played: the outs are a kept step played by its hint button, not a reply of the model now
fn handle_as(s: &Arc<Shared>, outs: Vec<Out>, played: bool) {
    for out in outs {
        match out {
            Out::Act(action @ Action::Tool { .. }) => {
                s.actions.tools_running.fetch_add(1, Ordering::SeqCst);
                let _ = tool_line().send((s.actions.clone(), action, s.speaker.clone(), played, s.actions.tools_stop()));
            }
            Out::Act(Action::Hint(hint)) => {
                {
                    let mut turn = s.turn.lock().unwrap();
                    if turn.mute_speech {
                        continue;
                    }
                    turn.hint_sent = true;
                }
                if !s.actions.dry.load(Ordering::SeqCst) {
                    let _ = s.events.send(TalkEvent::Hint(hint));
                }
            }
            Out::Act(Action::Wait(duration)) if duration == "0" => {
                let _ = s.events.send(TalkEvent::SilentWait);
            }
            Out::Act(Action::Look) => {
                if !s.actions.dry.load(Ordering::SeqCst) {
                    let _ = s.events.send(TalkEvent::Look);
                }
            }
            Out::Act(a) => {
                let (actions, speaker) = (s.actions.clone(), s.speaker.clone());
                std::thread::spawn(move || {
                    if let Err(say) = actions.run(&a, speaker.is_speaking()) {
                        speaker.say(&say, vec![]);
                    }
                });
            }
            Out::Say { text, cues } => {
                {
                    let mut turn = s.turn.lock().unwrap();
                    if turn.mute_speech {
                        continue;
                    }
                    turn.question |= text.contains('?');
                }
                let text = speech::clean_for_speech(&text);
                if !text.is_empty() {
                    say_log("tutor", &text);
                    crate::journal::jlog("reply", serde_json::json!({"text": text}));
                    crate::marks::mark("first_sentence");
                }
                let has_speech = !text.is_empty();
                let filler = cues.first().and_then(|a| opening_filler(s, a));
                let behind = crate::actions::pages_behind(&cues);
                let ready: Vec<ReadyGate> = cues
                    .into_iter()
                    .zip(behind)
                    .map(|(a, behind)| {
                        if let Action::Hint(hint) = a {
                            // a hint in its turn: shown once the goto before it is ready, before the speech after it
                            let (events, dry) = (s.events.clone(), s.actions.dry.load(Ordering::SeqCst));
                            s.turn.lock().unwrap().hint_sent = true;
                            return Box::new(move |_: &dyn Fn() -> bool| {
                                if !dry {
                                    let _ = events.send(TalkEvent::Hint(hint.clone()));
                                }
                                Ok(())
                            }) as ReadyGate;
                        }
                        let actions = s.actions.clone();
                        Box::new(move |cancelled: &dyn Fn() -> bool| {
                            if behind { actions.run_behind(&a, has_speech, cancelled) } else { actions.run_ready(&a, has_speech, cancelled) }
                        }) as ReadyGate
                    })
                    .collect();
                s.speaker.say_when_ready_or_fill(&text, vec![], ready, filler);
            }
            Out::Connect { pack, on } => {
                let _ = s.events.send(TalkEvent::Connect { pack, on });
            }
            Out::Step { hint, label, body, hints } => {
                let _ = s.events.send(TalkEvent::Step { hint, label, body, hints });
            }
            Out::Set { key, value, show } => {
                let _ = s.events.send(TalkEvent::Set { key, value, show, by: crate::rules::MODEL, deferred: None });
            }
            Out::Complaint(note) => {
                say_log("complaint", &note);
                let _ = std::fs::create_dir_all(&s.complaints);
                let path = s.complaints.join(format!("{}.md", chrono::Local::now().format("%Y-%m-%d")));
                let line = format!("- {} **inline complaint**: {note}\n\n", chrono::Local::now().format("%H:%M:%S"));
                let _ = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                    .and_then(|mut f| std::io::Write::write_all(&mut f, line.as_bytes()));
            }
        }
    }
}

/// The home folder of the person (USERPROFILE).
fn dirs_home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}
