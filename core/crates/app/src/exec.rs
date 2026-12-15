//! The PowerShell runner of the tool `run` (api_tools.rs), for an own model and for the tool grammar alike. A command
//! that matches tool_harness.run_ask (deleting, formatting, stopping) runs only with `yes` (the access rule of `run`).
//!
//! Every command run here is listed while it runs ([`running`]), so that the hint can offer «Дождаться» and
//! «Остановить» for a long one ([`stop`] ends it with the processes it started). The model gets the tail of the
//! output with a mark of the cut, the whole output is kept in a file of its own (the bash contract of Pi).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What `run` may do (config.json tool_harness: run_ask, run_timeout_s, output_chars, output_bytes, poll_ms, drain_ms).
#[derive(Debug, Clone)]
pub struct ExecCfg {
    /// commands that run only with the person's «да»: `| yes` in the marker
    pub ask: Vec<String>,
    pub timeout_s: f64,
    /// the most of the output that goes back to the model: its tail
    pub max_chars: usize,
    /// the most of each of stdout and stderr that is read and kept in the file of the output, bytes
    pub full_bytes: usize,
    /// the folder of the kept outputs (state folder/tool-output); None: not kept
    pub keep: Option<PathBuf>,
    /// how often a running command is looked at, ms
    pub poll_ms: u64,
    /// the most a finished command's pipes are waited for, ms: a process it started may still hold them
    pub drain_ms: u64,
}

/// The standard config's, so that no limit of a command has a number of its own in the code.
impl Default for ExecCfg {
    fn default() -> Self {
        crate::config::Config::default().exec(None)
    }
}

struct Job {
    id: u64,
    started: Instant,
    stop: Arc<AtomicBool>,
}

static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());
static NEXT_JOB: AtomicU64 = AtomicU64::new(1);

/// Where the whole outputs of the commands are kept: in the state folder of Daimo, never in the workspace.
pub fn outputs_dir(state: &Path) -> PathBuf {
    state.join("tool-output")
}

/// The command running longest now: its id and how long it runs.
pub fn running() -> Option<(u64, Duration)> {
    JOBS.lock().unwrap().iter().min_by_key(|job| job.started).map(|job| (job.id, job.started.elapsed()))
}

/// Stops a running command by its id; whether it was running.
pub fn stop(id: u64) -> bool {
    JOBS.lock().unwrap().iter().find(|job| job.id == id).map(|job| job.stop.store(true, Ordering::SeqCst)).is_some()
}

/// The entry of a command in the list, gone with it.
struct Listed(u64, Arc<AtomicBool>);

impl Listed {
    fn new() -> Self {
        let (id, stop) = (NEXT_JOB.fetch_add(1, Ordering::SeqCst), Arc::new(AtomicBool::new(false)));
        JOBS.lock().unwrap().push(Job { id, started: Instant::now(), stop: stop.clone() });
        Self(id, stop)
    }
}

impl Drop for Listed {
    fn drop(&mut self) {
        JOBS.lock().unwrap().retain(|job| job.id != self.0);
    }
}

/// Whether the command matches one of the patterns that ask first (case does not matter, whole words).
pub fn dangerous(cmd: &str, patterns: &[String]) -> bool {
    let words: Vec<String> = cmd.to_lowercase().split(|c: char| c.is_whitespace() || "|;&()".contains(c)).filter(|w| !w.is_empty()).map(String::from).collect();
    patterns.iter().any(|p| {
        let p: Vec<String> = p.to_lowercase().split_whitespace().map(String::from).collect();
        !p.is_empty() && words.windows(p.len()).any(|w| w == p.as_slice())
    })
}

/// What a command gave: its exit code (None when it was stopped or did not start), the tail of its output for the
/// model, and where its whole output is kept.
#[derive(Debug)]
pub struct Execution {
    pub code: Option<i32>,
    pub output: String,
    pub error: Option<String>,
    /// the output was longer than the model gets: `output` begins with «…»
    pub truncated: bool,
    pub full_output: Option<PathBuf>,
}

/// The text of a command with nothing kept, for the checks of this file.
#[cfg(test)]
pub fn run(cmd: &str, timeout: Duration, max: usize) -> String {
    let cfg = ExecCfg { timeout_s: timeout.as_secs_f64(), max_chars: max, full_bytes: max.saturating_mul(4).saturating_add(4), ..Default::default() };
    let result = run_in(cmd, None, &cfg, || false);
    result.error.unwrap_or(result.output)
}

/// Runs PowerShell in `cwd`, listed among the running commands until it ends; `cancelled` or [`stop`] ends it with
/// every process it started.
pub fn run_in(cmd: &str, cwd: Option<&Path>, cfg: &ExecCfg, cancelled: impl Fn() -> bool) -> Execution {
    use std::io::Read;
    use std::process::Stdio;

    let failed = |error| Execution { code: None, output: String::new(), error: Some(error), truncated: false, full_output: None };
    let timeout = Duration::try_from_secs_f64(cfg.timeout_s).unwrap_or(Duration::ZERO);
    let listed = Listed::new();
    let cancelled = || cancelled() || listed.1.load(Ordering::SeqCst);
    if cancelled() {
        return failed("cancelled".into());
    }
    let mut command = spawn::command("powershell");
    command.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", cmd])
        .stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return failed(format!("not started: {error}")),
    };
    let output_cap = cfg.full_bytes;
    let read = |mut pipe: Box<dyn Read + Send>| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut output = Vec::new();
            let mut buffer = [0; 8192];
            let mut truncated = false;
            while let Ok(count) = pipe.read(&mut buffer) {
                if count == 0 { break; }
                let kept = count.min(output_cap.saturating_sub(output.len()));
                output.extend_from_slice(&buffer[..kept]);
                truncated |= kept != count;
            }
            let _ = tx.send((output, truncated));
        });
        rx
    };
    let stdout = read(Box::new(child.stdout.take().unwrap()));
    let stderr = read(Box::new(child.stderr.take().unwrap()));
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if !cancelled() && started.elapsed() < timeout => std::thread::sleep(Duration::from_millis(cfg.poll_ms)),
            Ok(None) => {
                let error = if cancelled() { "cancelled".into() }
                    else { format!("stopped after {}s without an end", timeout.as_secs()) };
                // the command may have started processes that hold its pipes: the whole tree goes
                #[cfg(windows)]
                {
                    let _ = spawn::command("taskkill").args(["/PID", &child.id().to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null()).status();
                }
                let _ = child.kill();
                let _ = child.wait();
                return failed(error);
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return failed(format!("lost: {error}"));
            }
        }
    };
    let remaining = || timeout.saturating_sub(started.elapsed()).min(Duration::from_millis(cfg.drain_ms));
    let out = stdout.recv_timeout(remaining());
    let err = stderr.recv_timeout(remaining());
    let incomplete = out.is_err() || err.is_err();
    let ((out, out_limit), (err, err_limit)) = (out.unwrap_or_default(), err.unwrap_or_default());
    let (out, err) = (String::from_utf8_lossy(&out), String::from_utf8_lossy(&err));
    let all = if err.trim().is_empty() { out.into_owned() } else { format!("{out}{err}") };
    let (output, cut) = tail(&all, cfg.max_chars);
    let truncated = cut || out_limit || err_limit || incomplete;
    let output = if truncated && !cut { format!("…{output}") } else { output };
    let full_output = cfg.keep.as_deref().and_then(|dir| keep(dir, cmd, &all, listed.0));
    Execution { code: status.code(), output, error: None, truncated, full_output }
}

impl Execution {
    /// The result as a tool gives it to the model and to the hint: the exit code decides `ok`, not the text.
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "ok": self.code == Some(0), "exit_code": self.code, "output": self.output, "error": self.error,
            "truncated": self.truncated, "full_output": self.full_output.as_ref().map(|path| path.to_string_lossy()),
        })
    }
}

/// The last `max` characters, after «…» when something was cut before them.
fn tail(all: &str, max: usize) -> (String, bool) {
    let count = all.chars().count();
    if count <= max {
        return (all.to_string(), false);
    }
    let skip = count - max;
    (std::iter::once('…').chain(all.chars().skip(skip)).collect(), true)
}

/// The whole output in a file of its own: tool-output/<day>/<time>-<id>.txt, the command on its first line.
fn keep(dir: &Path, cmd: &str, all: &str, id: u64) -> Option<PathBuf> {
    let now = chrono::Local::now();
    let day = dir.join(now.format("%Y-%m-%d").to_string());
    let file = day.join(format!("{}-{id}.txt", now.format("%H%M%S")));
    std::fs::create_dir_all(&day).ok()?;
    std::fs::write(&file, format!("> {cmd}\n{all}")).ok()?;
    Some(file)
}



#[cfg(test)]
mod tests {
    /// The running commands are one list for the process (JOBS), and `running` names the oldest: tests that run
    /// commands side by side would find each other's. They run one at a time.
    fn serial() -> std::sync::MutexGuard<'static, ()> {
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        ONE.lock().unwrap_or_else(|e| e.into_inner())
    }

    use super::*;

    #[test]
    fn deleting_and_stopping_ask_first_reading_does_not() {
        let _one = serial();
        let p: Vec<String> = ["Remove-Item", "rm", "del", "rd", "format", "reg delete", "Stop-Process"].map(String::from).to_vec();
        assert!(dangerous("remove-item D:/x -Recurse", &p));
        assert!(dangerous("cmd /c del a.txt", &p));
        assert!(dangerous("reg delete HKCU/X", &p));
        assert!(!dangerous("Get-ChildItem D:/Notes", &p));
        assert!(!dangerous("Get-Content model.txt", &p), "a word inside another is not a match");
    }

    #[test]
    fn the_output_of_a_command_comes_back_cut() {
        let _one = serial();
        let out = run("Write-Output hello", std::time::Duration::from_secs(20), 1000);
        assert_eq!(out.trim(), "hello");
        let long = run("Write-Output ('x' * 50)", std::time::Duration::from_secs(20), 10);
        assert!(long.chars().count() <= 12, "{long}");
    }

    fn cfg(timeout_s: f64, max_chars: usize, keep: Option<&std::path::Path>) -> ExecCfg {
        ExecCfg { ask: vec![], timeout_s, max_chars, full_bytes: 1 << 20, keep: keep.map(Into::into), ..ExecCfg::default() }
    }

    fn alive(pid: &str) -> bool {
        run(&format!("if (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ 'alive' }} else {{ 'gone' }}"),
            std::time::Duration::from_secs(20), 100).trim() == "alive"
    }

    #[test]
    fn a_running_command_is_listed_and_stopped_with_the_processes_it_started() {
        let _one = serial();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let child = root.join("child.txt");
        let command = format!(
            "$PID | Out-File -Encoding ascii '{}'; $c = Start-Process powershell -ArgumentList '-NoProfile','-Command','Start-Sleep 60' -PassThru -NoNewWindow; $c.Id | Out-File -Encoding ascii '{}'; Wait-Process -Id $c.Id",
            root.join("shell.txt").display(), child.display());
        let config = cfg(60.0, 200, None);
        let started = std::time::Instant::now();
        let worker = { let root = root.clone(); std::thread::spawn(move || run_in(&command, Some(&root), &config, || false)) };
        let job = loop {
            if let (Some((id, _)), true) = (running(), child.is_file()) { break id; }
            assert!(started.elapsed().as_secs() < 30, "the command never started its child");
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        std::thread::sleep(std::time::Duration::from_millis(300));
        let pids: Vec<String> = ["shell.txt", "child.txt"].iter()
            .map(|f| std::fs::read_to_string(root.join(f)).unwrap().trim().to_string()).collect();
        assert!(pids.iter().all(|pid| alive(pid)), "both processes run before the stop");
        assert!(stop(job), "the running command is found by its id");
        let result = worker.join().unwrap();
        assert!(started.elapsed().as_secs() < 30, "stopped long before its 60 s");
        assert_eq!((result.code, result.error.as_deref()), (None, Some("cancelled")));
        assert!(running().is_none_or(|(id, _)| id != job), "a stopped command leaves the list");
        for pid in &pids {
            assert!(!alive(pid), "process {pid} outlived the stop");
        }
    }

    #[test]
    fn a_long_output_keeps_its_tail_and_the_whole_output_in_a_file() {
        let _one = serial();
        let dir = tempfile::tempdir().unwrap();
        let result = run_in("1..200 | ForEach-Object { \"line $_\" }", Some(dir.path()), &cfg(20.0, 40, Some(dir.path())), || false);
        assert_eq!(result.code, Some(0));
        assert!(result.truncated && result.output.starts_with('…'), "{}", result.output);
        assert!(result.output.trim_end().ends_with("line 200"), "the tail, where errors are, stays: {}", result.output);
        assert!(result.output.chars().count() <= 41);
        let full = std::fs::read_to_string(result.full_output.as_ref().expect("the full output is kept")).unwrap();
        assert!(full.contains("line 1\n") || full.contains("line 1\r\n"));
        assert!(full.contains("line 200"));
        let short = run_in("Write-Output ok", Some(dir.path()), &cfg(20.0, 40, Some(dir.path())), || false);
        assert!(!short.truncated && short.output.trim() == "ok" && short.full_output.is_some());
    }

    #[test]
    fn a_timeout_stops_the_command_without_an_exit_code() {
        let _one = serial();
        let dir = tempfile::tempdir().unwrap();
        let started = std::time::Instant::now();
        let result = run_in("Start-Sleep 30", Some(dir.path()), &cfg(1.0, 40, None), || false);
        assert!(started.elapsed().as_secs() < 15);
        assert_eq!(result.code, None);
        assert!(result.error.unwrap().contains("stopped after"));
        let failed = run_in("exit 3", Some(dir.path()), &cfg(20.0, 40, None), || false);
        assert_eq!((failed.code, failed.error), (Some(3), None));
    }
}
