//! Persistent Codex app-server connection using the user's existing CLI sign-in.
use crate::protocol::Ev;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin},
    sync::{mpsc, oneshot},
};

pub fn session_file(root: &Path, mode: &str) -> PathBuf {
    root.join(format!("voice-session-codex-{mode}.json"))
}

pub fn events(v: &Value) -> Vec<Ev> {
    let p = &v["params"];
    match v["method"].as_str().unwrap_or_default() {
        "item/agentMessage/delta" => p["delta"].as_str().map(|s| vec![Ev::Text(s.into())]).unwrap_or_default(),
        "item/reasoning/summaryTextDelta" => p["delta"].as_str().map(|s| vec![Ev::Thinking(s.into())]).unwrap_or_default(),
        "turn/started" => vec![Ev::MessageStart { model: None }],
        // the conversation as it stands is the input of its last request, total adds up the whole thread
        "thread/tokenUsage/updated" => p["tokenUsage"]["last"]["inputTokens"].as_u64().map(|input_tokens| vec![Ev::Usage { input_tokens }]).unwrap_or_default(),
        "item/started"
            if matches!(
                p["item"]["type"].as_str(),
                Some("commandExecution" | "mcpToolCall" | "fileChange" | "webSearch" | "imageView" | "collabAgentToolCall")
            ) =>
        {
            // the item itself is what it does (its command, query, server): the talk says it aloud at once
            let name: String = p["item"]["type"].as_str().unwrap().into();
            vec![Ev::ToolStart(name.clone()), Ev::ToolCall { name, args: p["item"].clone() }]
        }
        "item/completed" if p["item"]["type"] == "agentMessage" => vec![Ev::BlockEnd],
        "turn/completed" => vec![Ev::TurnDone {
            error: (p["turn"]["status"] == "failed")
                .then(|| p["turn"]["error"]["message"].as_str().unwrap_or("Codex turn failed").into()),
        }],
        _ => vec![],
    }
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

fn disconnect_error(active_turn: Option<String>, closing: bool) -> Option<Ev> {
    (active_turn.is_some() && !closing).then(|| Ev::TurnDone { error: Some("Codex process ended".into()) })
}
pub struct Codex {
    child: Child,
    stdin: Arc<tokio::sync::Mutex<ChildStdin>>,
    pending: Pending,
    seq: AtomicU64,
    thread: String,
    turn: Arc<Mutex<Option<String>>>,
    tx: mpsc::UnboundedSender<Ev>,
    effort: Option<String>,
    closing: Arc<AtomicBool>,
}

/// The error Codex writes at every turn of a thread in which a tool call was cut before its output (2026-11-16:
/// a cut-in during a command): each turn of that thread then waits and fails, so a new thread is taken.
pub const BROKEN_THREAD: &str = "Custom tool call output is missing";

/// Said when a saved thread could not be taken back and a new one was started.
pub const RESUME_FAILED: &str = "the saved Codex thread could not be read, a new one is started";

pub fn broken_thread(stderr_line: &str) -> bool {
    stderr_line.contains(BROKEN_THREAD)
}

/// How a connection begins its thread.
pub enum Begin<'a> {
    New,
    /// the saved thread goes on
    Resume(&'a str),
    /// a copy of a thread up to one of its turns, kept in memory only: a recorded case replayed without touching
    /// the real conversation
    Fork { thread: &'a str, last_turn: &'a str },
}

impl Codex {
    #[allow(clippy::too_many_arguments)]
    pub async fn start(
        exe: &Path,
        model: Option<&str>,
        effort: Option<String>,
        cwd: &Path,
        system: &str,
        resume: Option<&str>,
        sandbox: &str,
        stderr: &Path,
    ) -> Result<(Self, mpsc::UnboundedReceiver<Ev>), String> {
        let begin = resume.map_or(Begin::New, Begin::Resume);
        Self::start_with(exe, model, effort, cwd, system, begin, sandbox, stderr).await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn start_with(
        exe: &Path,
        model: Option<&str>,
        effort: Option<String>,
        cwd: &Path,
        system: &str,
        begin: Begin<'_>,
        sandbox: &str,
        stderr: &Path,
    ) -> Result<(Self, mpsc::UnboundedReceiver<Ev>), String> {
        Self::start_with_overrides(exe, model, effort, cwd, system, begin, sandbox, stderr, &[]).await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn start_with_overrides(
        exe: &Path,
        model: Option<&str>,
        effort: Option<String>,
        cwd: &Path,
        system: &str,
        begin: Begin<'_>,
        sandbox: &str,
        stderr: &Path,
        overrides: &[String],
    ) -> Result<(Self, mpsc::UnboundedReceiver<Ev>), String> {
        let resume = match begin {
            Begin::Resume(id) => Some(id),
            _ => None,
        };
        let fork = match begin {
            Begin::Fork { thread, last_turn } => Some((thread, last_turn)),
            _ => None,
        };
        let (mut me, rx) = Self::connect(exe, cwd, stderr, overrides).await?;
        me.effort = effort;
        let mut params = json!({"cwd":cwd,"approvalPolicy":"never","sandbox":sandbox,"developerInstructions":system});
        if let Some(model) = model {
            params["model"] = json!(model);
        }
        let result = match (resume, fork) {
            (_, Some((thread, last_turn))) => {
                let mut f = params.clone();
                (f["threadId"], f["lastTurnId"], f["ephemeral"], f["excludeTurns"]) = (json!(thread), json!(last_turn), json!(true), json!(true));
                me.request("thread/fork", f).await?
            }
            (Some(id), None) => {
                let mut with_id = params.clone();
                with_id["threadId"] = json!(id);
                match me.request("thread/resume", with_id).await {
                    Ok(r) => r,
                    // A saved thread can become unreadable. Keep the voice available on a new thread.
                    Err(e) => {
                        use std::io::Write as _;
                        if let Ok(mut log) = std::fs::OpenOptions::new().append(true).open(stderr) {
                            let _ = writeln!(log, "{RESUME_FAILED}: {e}");
                        }
                        me.request("thread/start", params).await?
                    }
                }
            }
            (None, None) => me.request("thread/start", params).await?,
        };
        me.thread = result["thread"]["id"].as_str().ok_or("Codex returned no thread ID")?.into();
        let _ = me.tx.send(Ev::Init { session_id: me.thread.clone() });
        Ok((me, rx))
    }

    /// Deletes a persisted thread through the app server without opening a conversation.
    pub async fn delete_thread(exe: &Path, cwd: &Path, stderr: &Path, id: &str) -> Result<(), String> {
        let (server, _events) = Self::connect(exe, cwd, stderr, &[]).await?;
        server.request("thread/delete", json!({"threadId":id})).await.map(|_| ())
    }

    async fn connect(exe: &Path, cwd: &Path, stderr: &Path, overrides: &[String]) -> Result<(Self, mpsc::UnboundedReceiver<Ev>), String> {
        let mut cmd = spawn::tokio_command(exe);
        for value in overrides {
            cmd.args(["--config", value]);
        }
        cmd.arg("app-server").current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());
        let mut child = cmd.kill_on_drop(true).spawn().map_err(|e| e.to_string())?;
        let stdin = Arc::new(tokio::sync::Mutex::new(child.stdin.take().unwrap()));
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::unbounded_channel();
        // its errors go to the log as before, and a broken thread is told to the talk at once
        let mut log = std::fs::OpenOptions::new().create(true).append(true).open(stderr).map_err(|e| e.to_string())?;
        let (errs, broken_tx) = (child.stderr.take().unwrap(), tx.clone());
        tokio::spawn(async move {
            use std::io::Write as _;
            let mut lines = BufReader::new(errs).lines();
            let mut told = false;
            while let Ok(Some(line)) = lines.next_line().await {
                let _ = writeln!(log, "{line}");
                if !told && broken_thread(&line) {
                    told = true;
                    let _ = broken_tx.send(Ev::TurnDone { error: Some(BROKEN_THREAD.into()) });
                }
            }
        });
        let pending: Pending = Default::default();
        let turn = Arc::new(Mutex::new(None));
        let closing = Arc::new(AtomicBool::new(false));
        let reader_closing = closing.clone();
        let (p, t, out, input) = (pending.clone(), turn.clone(), tx.clone(), stdin.clone());
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                if let Some(id) = v["id"].as_u64() {
                    if v.get("method").is_some() {
                        // Unexpected interactive requests must fail visibly, never hang the voice loop.
                        let reply = json!({"id":id,"error":{"code":-32601,"message":"Interactive requests are not supported by the voice client"}});
                        let mut w = input.lock().await;
                        let _ = w.write_all(format!("{reply}\n").as_bytes()).await;
                        let _ = w.flush().await;
                    } else if let Some(waiter) = p.lock().unwrap().remove(&id) {
                        // Register before waking send(): the caller can interrupt before turn/started arrives.
                        // Keeping this in the reader also preserves ordering with turn/completed.
                        if v["result"]["turn"]["status"] == "inProgress" {
                            *t.lock().unwrap() = v["result"]["turn"]["id"].as_str().map(String::from);
                        }
                        let _ = waiter.send(if v.get("error").is_some() {
                            Err(v["error"].to_string())
                        } else {
                            Ok(v["result"].clone())
                        });
                    }
                }
                if v["method"] == "turn/started" {
                    *t.lock().unwrap() = v["params"]["turn"]["id"].as_str().map(String::from);
                }
                if v["method"] == "turn/completed" {
                    *t.lock().unwrap() = None;
                }
                for e in events(&v) {
                    let _ = out.send(e);
                }
            }
            for (_, waiter) in p.lock().unwrap().drain() {
                let _ = waiter.send(Err("Codex process ended".into()));
            }
            let active_turn = t.lock().unwrap().take();
            if let Some(error) = disconnect_error(active_turn, reader_closing.load(Ordering::SeqCst)) {
                let _ = out.send(error);
            }
        });
        let me = Self { child, stdin, pending, seq: AtomicU64::new(1), thread: String::new(), turn, tx, effort: None, closing };
        me.request(
            "initialize",
            json!({"clientInfo":{"name":"tutor_mcp","title":"Voice assistant","version":"0.1.0"}}),
        )
        .await?;
        me.write(json!({"method":"initialized","params":{}})).await?;
        Ok((me, rx))
    }
    async fn write(&self, v: Value) -> Result<(), String> {
        let mut w = self.stdin.lock().await;
        w.write_all(format!("{v}\n").as_bytes()).await.map_err(|e| e.to_string())?;
        w.flush().await.map_err(|e| e.to_string())
    }
    async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.seq.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let result = async {
            self.write(json!({"id":id,"method":method,"params":params})).await?;
            tokio::time::timeout(std::time::Duration::from_secs(60), rx)
                .await
                .map_err(|_| format!("Codex {method} timed out"))?
                .map_err(|_| "Codex disconnected".to_string())?
        }
        .await;
        self.pending.lock().unwrap().remove(&id);
        result
    }
    pub async fn send(&self, text: &str) -> Result<(), String> {
        self.send_input(text, None).await
    }

    pub(crate) async fn send_image(&self, text: &str, png_base64: &str) -> Result<(), String> {
        self.send_input(text, Some(png_base64)).await
    }

    async fn send_input(&self, text: &str, image: Option<&str>) -> Result<(), String> {
        let mut input = vec![json!({"type":"text", "text":text, "text_elements":[]})];
        if let Some(image) = image {
            input.push(json!({"type":"image", "url":format!("data:image/png;base64,{image}")}));
        }
        let mut p = json!({"threadId":self.thread,"input":input});
        if let Some(e) = &self.effort {
            p["effort"] = json!(e);
        }
        self.request("turn/start", p).await.map(|_| ())
    }
    pub async fn interrupt(&self) -> Result<(), String> {
        for attempt in 0..10 {
            let turn = self.turn.lock().unwrap().clone();
            let Some(id) = turn else { return Ok(()) };
            match self.request("turn/interrupt", json!({"threadId":self.thread,"turnId":id})).await {
                Ok(_) => return Ok(()),
                Err(e) if e.contains("no active turn") && attempt < 9 => {
                    // turn/started can arrive before the server installs its interrupt handle.
                    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
    pub async fn kill(mut self) {
        self.closing.store(true, Ordering::SeqCst);
        let _ = self.child.kill().await;
        let _ = self.child.wait().await;
    }
}

#[cfg(test)]
mod broken_tests {
    use super::*;

    #[test]
    fn disconnect_only_fails_an_unfinished_turn() {
        assert_eq!(disconnect_error(None, false), None, "the response already finished");
        assert_eq!(
            disconnect_error(Some("active".into()), false),
            Some(Ev::TurnDone { error: Some("Codex process ended".into()) }),
        );
        assert_eq!(disconnect_error(Some("active".into()), true), None, "intentional shutdown");
    }

    #[test]
    fn a_thread_with_a_tool_call_left_without_its_output_is_broken() {
        let line = "\u{1b}[2m2026-11-22T01:57:59Z\u{1b}[0m \u{1b}[31mERROR\u{1b}[0m codex_core::util: Custom tool call output is missing for call id: call_d4134";
        assert!(broken_thread(line), "every turn of such a thread waits and fails: start a new one");
        assert!(!broken_thread("ERROR codex_models_manager::manager: failed to refresh available models: stream disconnected"));
    }
}

#[cfg(test)]
mod item_tests {
    use super::*;

    #[test]
    fn a_started_command_or_search_comes_with_what_it_does() {
        let started = |item: Value| events(&json!({"method": "item/started", "params": {"item": item}}));
        let cmd = json!({"type": "commandExecution", "command": "rg -n rope", "commandActions": [{"type": "search"}]});
        assert_eq!(
            started(cmd.clone()),
            vec![Ev::ToolStart("commandExecution".into()), Ev::ToolCall { name: "commandExecution".into(), args: cmd }]
        );
        let web = json!({"type": "webSearch", "query": "wan dit"});
        assert_eq!(started(web.clone()), vec![Ev::ToolStart("webSearch".into()), Ev::ToolCall { name: "webSearch".into(), args: web }]);
        assert!(started(json!({"type": "reasoning"})).is_empty(), "thinking is not a tool");
    }

    /// The size of the conversation is the input of its last request: `total` adds up every request of the thread,
    /// a block of a mode counts tokens of the conversation as it stands (modes.rs, Schedule::due).
    #[test]
    fn the_tokens_of_the_conversation_are_the_input_of_the_last_request() {
        let usage = json!({"method": "thread/tokenUsage/updated", "params": {"threadId": "t", "turnId": "u", "tokenUsage": {
            "total": {"inputTokens": 33000, "cachedInputTokens": 28800, "outputTokens": 152},
            "last": {"inputTokens": 16563, "cachedInputTokens": 16256, "outputTokens": 81},
            "modelContextWindow": 272000}}});
        assert_eq!(events(&usage), vec![Ev::Usage { input_tokens: 16563 }]);
        let no_last = json!({"method": "thread/tokenUsage/updated", "params": {"tokenUsage": {"total": {"inputTokens": 5}}}});
        assert!(events(&no_last).is_empty(), "no last request: nothing to count");
    }
}
