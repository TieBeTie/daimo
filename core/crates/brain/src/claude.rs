//! Claude Code as `claude -p`, one process for the whole conversation: messages go in on stdin, the answer streams
//! out token by token, every tool of Claude Code is there. The same flags as voice/brains/claude_cli.py.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::{mpsc, Mutex};

use crate::protocol::{Ev, Parser};

#[derive(Debug, Clone)]
pub struct ClaudeCfg {
    pub exe: PathBuf,
    pub model: String,
    pub effort: Option<String>,
    /// --autocompact: "auto" or a number of tokens
    pub autocompact: Option<String>,
    pub permission_mode: String,
    pub system_prompt_file: PathBuf,
    /// the folder it runs in: the tutor's own empty one, or that of a conversation picked from the menu
    pub cwd: PathBuf,
    /// the packs that are on: --disallowedTools, --mcp-config
    pub pack_args: Vec<String>,
    /// no claude.ai connector pack is on: the connectors are not even connected (58 tools at every start)
    pub connectors_off: bool,
    pub remote_control: bool,
    pub stderr_log: Option<PathBuf>,
}

impl ClaudeCfg {
    pub fn args(&self, resume: Option<&str>) -> Vec<String> {
        let mut a: Vec<String> = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"]
            .into_iter()
            .chain(["--include-partial-messages", "--verbose", "--model"])
            .map(String::from)
            .collect();
        a.push(self.model.clone());
        if let Some(e) = &self.effort {
            a.extend(["--effort".into(), e.clone()]);
        }
        if let Some(w) = &self.autocompact {
            a.extend(["--autocompact".into(), w.clone()]);
        }
        a.extend(["--system-prompt-file".into(), self.system_prompt_file.display().to_string()]);
        a.extend(["--permission-mode".into(), self.permission_mode.clone()]);
        // my own settings stay out: they bring the Premiere server, 113 tools in every request
        a.extend(["--setting-sources".into(), String::new()]);
        a.extend(self.pack_args.iter().cloned());
        if self.connectors_off {
            a.push("--strict-mcp-config".into());
        }
        a.push("--disable-slash-commands".into());
        if let Some(id) = resume {
            a.extend(["--resume".into(), id.to_string()]);
        }
        a
    }
}

impl ClaudeCfg {
    /// The control requests written to the process once it is up, in this order: Remote Control, which takes the
    /// conversation back with the mode it had there, then the permission mode of the settings as the last word.
    pub fn after_start(&self, reattach: Option<&str>) -> Vec<serde_json::Value> {
        let mut out = Vec::new();
        if self.remote_control {
            let mut request = json!({"subtype": "remote_control", "enabled": true, "keep_session_on_exit": true});
            if let Some(r) = reattach {
                request["reattach_session_id"] = json!(r);
            }
            out.push(json!({"type": "control_request", "request_id": request_id("rc"), "request": request}));
        }
        let request = json!({"subtype": "set_permission_mode", "mode": self.permission_mode});
        out.push(json!({"type": "control_request", "request_id": request_id("pm"), "request": request}));
        out
    }
}

pub struct Claude {
    child: Child,
    stdin: Mutex<ChildStdin>,
}

fn request_id(prefix: &str) -> String {
    format!("{prefix}_{}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())
}

impl Claude {
    /// Starts the process; what it does comes on the channel, which closes when the process ends.
    pub async fn start(
        cfg: &ClaudeCfg,
        resume: Option<&str>,
        reattach: Option<&str>,
    ) -> std::io::Result<(Self, mpsc::UnboundedReceiver<Ev>)> {
        let mut cmd = spawn::tokio_command(&cfg.exe);
        cmd.args(cfg.args(resume)).current_dir(&cfg.cwd).stdin(Stdio::piped()).stdout(Stdio::piped());
        cmd.stderr(match &cfg.stderr_log {
            Some(p) => std::fs::OpenOptions::new().create(true).append(true).open(p)?.into(),
            None => Stdio::null(),
        });
        if cfg.connectors_off {
            cmd.env("ENABLE_CLAUDEAI_MCP_SERVERS", "false");
        }
        let mut child = cmd.kill_on_drop(true).spawn()?;
        let stdout = child.stdout.take().expect("piped");
        let stdin = child.stdin.take().expect("piped");
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            let mut parser = Parser::new();
            while let Ok(Some(line)) = lines.next_line().await {
                for ev in parser.line(&line) {
                    if tx.send(ev).is_err() {
                        return;
                    }
                }
            }
        });
        let me = Self { child, stdin: Mutex::new(stdin) };
        for request in cfg.after_start(reattach) {
            me.write(request).await?;
        }
        Ok((me, rx))
    }

    async fn write(&self, v: serde_json::Value) -> std::io::Result<()> {
        let mut s = self.stdin.lock().await;
        s.write_all(format!("{v}\n").as_bytes()).await?;
        s.flush().await
    }

    /// One message of mine.
    pub async fn send(&self, text: &str) -> std::io::Result<()> {
        self.write(json!({"type": "user", "message": {"role": "user", "content": text}})).await
    }

    /// Stops the answer being written.
    pub(crate) async fn send_image(&self, text: &str, png_base64: &str) -> std::io::Result<()> {
        self.write(json!({"type": "user", "message": {"role": "user", "content": [
            {"type":"text", "text":text},
            {"type":"image", "source":{"type":"base64", "media_type":"image/png", "data":png_base64}},
        ]}})).await
    }

    pub async fn interrupt(&self) -> std::io::Result<()> {
        let id = request_id("int");
        self.write(json!({"type": "control_request", "request_id": id, "request": {"subtype": "interrupt"}})).await
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Ends the process together with what it started (a test, a build).
    pub async fn kill(mut self) {
        if let Some(pid) = self.child.id() {
            let _ = spawn::tokio_command("taskkill").args(["/T", "/F", "/PID", &pid.to_string()]).output().await;
        }
        let _ = self.child.kill().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> ClaudeCfg {
        ClaudeCfg {
            exe: "claude".into(),
            model: "sonnet".into(),
            effort: Some("high".into()),
            autocompact: Some("300000".into()),
            permission_mode: "bypassPermissions".into(),
            system_prompt_file: "sys.txt".into(),
            cwd: ".".into(),
            pack_args: vec!["--disallowedTools".into(), "mcp__claude_ai_Gmail".into()],
            connectors_off: true,
            remote_control: true,
            stderr_log: None,
        }
    }

    #[test]
    fn the_flags_of_the_python_tutor() {
        let a = cfg().args(Some("abc"));
        let s = a.join(" ");
        assert!(s.starts_with("-p --input-format stream-json --output-format stream-json --include-partial-messages"));
        assert!(
            s.contains("--model sonnet --effort high --autocompact 300000 --system-prompt-file sys.txt --permission-mode bypassPermissions")
        );
        let i = a.iter().position(|x| x == "--setting-sources").unwrap();
        assert_eq!(a[i + 1], "", "no setting sources at all");
        assert!(s.contains(
            "--disallowedTools mcp__claude_ai_Gmail --strict-mcp-config --disable-slash-commands --resume abc"
        ));
    }

    /// The talk of 2026-12-13: started with bypassPermissions, the conversation taken back with Remote Control ran in
    /// «default» and every write to a note was refused. The mode of the settings is asked again after Remote Control,
    /// as the last word, and also without it.
    #[test]
    fn the_permission_mode_is_asked_again_after_remote_control() {
        let asked = cfg().after_start(Some("cse_1"));
        let kinds: Vec<&str> = asked.iter().map(|r| r["request"]["subtype"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["remote_control", "set_permission_mode"]);
        assert_eq!(asked[0]["request"]["reattach_session_id"], "cse_1");
        assert_eq!(asked[1]["request"]["mode"], "bypassPermissions");
        assert!(asked.iter().all(|r| r["type"] == "control_request" && r["request_id"].as_str().is_some_and(|id| !id.is_empty())));
        let alone = ClaudeCfg { remote_control: false, ..cfg() }.after_start(None);
        assert_eq!(alone.len(), 1);
        assert_eq!(alone[0]["request"]["subtype"], "set_permission_mode");
    }

    #[test]
    fn connectors_on_drops_the_strict_flag() {
        let mut c = cfg();
        c.connectors_off = false;
        assert!(!c.args(None).iter().any(|x| x == "--strict-mcp-config" || x == "--resume"));
    }
}
