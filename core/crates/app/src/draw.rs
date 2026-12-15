//! [[draw: ...]]: a model writes a Manim scene, Manim renders one still, the PNG lands next to the open note.
//!
//! The drawing model gets the Manim skill (voice/draw/manim_skill) as reference and has no tools: it only returns
//! text. That text is cleaned, checked and then run by Manim in its own environment (~/.tutor-mcp/manim-venv); if the
//! render fails, the model gets the error once or twice and tries again. Which model writes the scene is
//! "draw_brain" in config.json: claude (Claude Code CLI), codex (Codex CLI) or openai (an OpenAI-compatible API).
//! The scene is parsed and checked by the Python of that environment (CHECK below): it is Python code, and only
//! Python's own parser reads it right.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use serde_json::Value;

/// Run by Manim's Python on scene.py: drops the prose after the last line that still parses, writes the file back,
/// and prints why it must not run, or nothing. Only manim, numpy and math may be imported, and nothing that touches
/// files, processes or the network may be named: the code comes from a model, not from me.
const CHECK: &str = r#"
import ast, sys
path = sys.argv[1]
lines = open(path, encoding="utf-8").read().split("\n")
code = "\n".join(lines).strip() + "\n"
for _ in range(8):
    code = "\n".join(lines).strip() + "\n"
    try:
        ast.parse(code)
        break
    except SyntaxError:
        if not lines:
            break
        lines.pop()
open(path, "w", encoding="utf-8", newline="\n").write(code)
ALLOWED = {"manim", "numpy", "math"}
NAMES = {"os", "sys", "subprocess", "shutil", "pathlib", "socket", "requests", "urllib", "open", "eval", "exec",
         "compile", "__import__", "input", "globals", "locals", "getattr", "setattr"}
def why():
    try:
        tree = ast.parse(code)
    except SyntaxError as e:
        return f"syntax error: {e}"
    if "Fig" not in [n.name for n in ast.walk(tree) if isinstance(n, ast.ClassDef)]:
        return "no class Fig"
    for n in ast.walk(tree):
        if isinstance(n, ast.Import) and any(a.name.split(".")[0] not in ALLOWED for a in n.names):
            return "forbidden import"
        if isinstance(n, ast.ImportFrom) and (n.module or "").split(".")[0] not in ALLOWED:
            return "forbidden import"
        if isinstance(n, ast.Name) and n.id in NAMES:
            return f"forbidden name {n.id}"
        if isinstance(n, ast.Attribute) and n.attr in NAMES | {"system", "popen", "read_text", "write_text"}:
            return f"forbidden attribute {n.attr}"
    return ""
print(why())
"#;

pub struct Draw {
    /// voice/: config.json and draw/ with the prompt and the skill
    pub voice_dir: PathBuf,
    /// ~/.tutor-mcp: the Manim environment, the work folder, active.json, figures/
    pub state_dir: PathBuf,
    /// the Claude Code CLI, for draw_brain claude
    pub claude: PathBuf,
}

/// The base prompt, the memo and every file of the skill, in this order.
pub fn system_prompt(draw_dir: &Path) -> std::io::Result<String> {
    let read = |p: PathBuf| std::fs::read_to_string(p).map(|s| s.trim().to_string());
    let mut parts = vec![
        read(draw_dir.join("base.txt"))?,
        read(draw_dir.join("memo.txt"))?,
        "Reference documentation for Manim Community Edition (use it):".to_string(),
    ];
    let skill = draw_dir.join("manim_skill");
    let mut rules: Vec<PathBuf> = std::fs::read_dir(skill.join("rules"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .collect();
    rules.sort();
    for f in std::iter::once(skill.join("SKILL.md")).chain(rules) {
        let name = f.file_name().unwrap_or_default().to_string_lossy().to_string();
        parts.push(format!("=== {name} ===\n{}", read(f)?));
    }
    Ok(parts.join("\n\n") + "\n")
}

/// The answer without its code fences.
pub fn unfence(text: &str) -> String {
    text.replace('\r', "").split('\n').filter(|l| !l.trim().starts_with("```")).collect::<Vec<_>>().join("\n")
}

/// assets/manim next to the note that is open now, else ~/.tutor-mcp/figures.
pub fn destination(state_dir: &Path) -> PathBuf {
    let open = std::fs::read_to_string(state_dir.join("active.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v["path"].as_str().map(PathBuf::from));
    match open {
        Some(p)
            if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) && p.parent().is_some_and(Path::is_dir) =>
        {
            p.parent().unwrap().join("assets").join("manim")
        }
        _ => state_dir.join("figures"),
    }
}

/// `codex` from config.json, from PATH, or the newest one the Codex desktop app brings with it (it keeps an old one
/// in bin/ and the current one in a folder named by a hash that changes with every update).
/// codex.exe where the official installer of Codex puts it, under %LOCALAPPDATA%.
pub(crate) fn codex_installed_in(local: &std::path::Path) -> Option<PathBuf> {
    Some(local.join("Programs").join("OpenAI").join("Codex").join("bin").join("codex.exe")).filter(|p| p.is_file())
}

#[cfg(test)]
mod codex_place_tests {
    #[test]
    fn codex_installed_by_its_official_script_is_found_without_a_new_path() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(super::codex_installed_in(d.path()), None);
        let bin = d.path().join("Programs/OpenAI/Codex/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("codex.exe"), "").unwrap();
        assert_eq!(super::codex_installed_in(d.path()), Some(bin.join("codex.exe")));
    }
}

pub(crate) fn codex_exe(cfg: &Value) -> Option<PathBuf> {
    if let Some(p) = cfg["codex"]["path"].as_str() {
        return Some(p.into());
    }
    if let Some(p) = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|d| d.join("codex.exe"))
        .find(|p| p.is_file())
    {
        return Some(p);
    }
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    // where the official install.ps1 puts it (Programs\OpenAI\Codex\bin, 2026-11): the PATH it adds reaches only
    // programs started after it, not this one
    if let Some(p) = codex_installed_in(&local) {
        return Some(p);
    }
    let bins = local.join("OpenAI/Codex/bin");
    let mut found = Vec::new();
    let mut dirs = vec![bins];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                dirs.push(p);
            } else if p.file_name().is_some_and(|n| n == "codex.exe") {
                found.push((e.metadata().and_then(|m| m.modified()).ok()?, p));
            }
        }
    }
    found.into_iter().max().map(|(_, p)| p)
}

fn run_with_input(mut cmd: Command, input: &str, cwd: &Path) -> std::io::Result<std::process::Output> {
    use std::io::Write;
    let mut child = cmd.current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let input = input.to_string();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let out = child.wait_with_output();
    let _ = writer.join();
    out
}

fn str_or<'a>(v: &'a Value, default: &'a str) -> &'a str {
    v.as_str().unwrap_or(default)
}

fn failure_detail(stdout: &[u8], stderr: &[u8]) -> String {
    let err = String::from_utf8_lossy(stderr);
    let out = String::from_utf8_lossy(stdout);
    let message = if err.trim().is_empty() { out.trim() } else { err.trim() };
    message.chars().rev().take(600).collect::<Vec<_>>().into_iter().rev().collect()
}

/// The platform and the Claude model that draw: draw_brain and draw_model when chosen, else the chat's brain and model.
fn drawer(cfg: &Value) -> (&str, &str) {
    fn set(v: &Value) -> Option<&str> { v.as_str().filter(|s| !s.is_empty()) }
    let platform = set(&cfg["draw_brain"]).or(set(&cfg["brain"])).unwrap_or("claude");
    let model = set(&cfg["draw_model"]).or(set(&cfg["model"])).unwrap_or("haiku");
    (platform, model)
}

/// One answer of the drawing model.
fn ask(cfg: &Value, claude: &Path, system: &str, request: &str, work: &Path) -> Result<String, String> {
    let (platform, model) = drawer(cfg);
    match platform {
        "claude" => {
            let prompt = work.join("system.txt"); // a file: the prompt is too long for the command line
            std::fs::write(&prompt, system).map_err(|e| e.to_string())?;
            let mut cmd = spawn::command(claude);
            cmd.args(["-p", "--model", model, "--effort"])
                .arg(str_or(&cfg["draw_effort"], "low"))
                .args(["--tools", "", "--setting-sources", "", "--disable-slash-commands", "--no-session-persistence"])
                .arg("--system-prompt-file")
                .arg(&prompt);
            let out = run_with_input(cmd, request, work).map_err(|e| format!("claude did not start: {e}"))?;
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            if !out.status.success() || text.trim().is_empty() {
                let tail = failure_detail(&out.stdout, &out.stderr);
                return Err(format!("claude failed ({}): {tail}", out.status));
            }
            Ok(text)
        }
        "codex" => {
            let exe = codex_exe(cfg).ok_or("codex was not found: install the Codex CLI or set codex.path")?;
            let c = &cfg["codex"];
            let answer = work.join("codex-answer.txt");
            let _ = std::fs::remove_file(&answer);
            let mut cmd = spawn::command(exe);
            cmd.args(["exec", "--json", "--skip-git-repo-check"]);
            if c["ignore_user_config"].as_bool().unwrap_or(true) {
                cmd.arg("--ignore-user-config"); // a key in ~/.codex/config.toml this CLI does not know stops it
            }
            if let Some(m) = c["draw_model"].as_str().or(c["model"].as_str()) {
                cmd.args(["-m", m]);
            }
            if let Some(e) = c["draw_effort"].as_str() {
                cmd.args(["-c", &format!("model_reasoning_effort=\"{e}\"")]);
            }
            cmd.args(["--ephemeral", "-s", "read-only", "-o"]).arg(&answer).arg("-");
            // the system text goes in front of the request: AGENTS.md is cut at a size the Manim reference exceeds
            let input = format!("{system}\n\n=== THE REQUEST ===\n\n{request}");
            let out = run_with_input(cmd, &input, work).map_err(|e| format!("codex did not start: {e}"))?;
            match std::fs::read_to_string(&answer) {
                Ok(t) if !t.trim().is_empty() => Ok(t),
                _ => Err(format!("codex gave no answer ({})", out.status)),
            }
        }
        "openai" => {
            let c = &cfg["openai"];
            let key = std::env::var(str_or(&c["api_key_env"], "OPENAI_API_KEY")).unwrap_or_default();
            let url = format!(
                "{}/chat/completions",
                str_or(&c["base_url"], "https://api.openai.com/v1").trim_end_matches('/')
            );
            let model = c["draw_model"].as_str().or(c["model"].as_str()).unwrap_or("gpt-4o-mini");
            let body = serde_json::json!({"model": model, "messages": [
                {"role": "system", "content": system}, {"role": "user", "content": request}]});
            let mut resp = ureq::post(&url)
                .header("Authorization", &format!("Bearer {key}"))
                .header("Content-Type", "application/json")
                .send(body.to_string())
                .map_err(|e| format!("openai: {e}"))?;
            let text = resp.body_mut().read_to_string().map_err(|e| format!("openai: {e}"))?;
            let v: Value = serde_json::from_str(&text).map_err(|e| format!("openai: {e}"))?;
            v["choices"][0]["message"]["content"].as_str().map(String::from).ok_or_else(|| format!("openai: {text}"))
        }
        other => Err(format!("unknown platform {other:?}: one of claude, codex, openai")),
    }
}

impl Draw {
    fn manim_python(&self) -> PathBuf {
        self.state_dir.join("manim-venv/Scripts/python.exe")
    }

    /// Cleans scene.py in place and says why it must not run, or "".
    fn check(&self, script: &Path) -> Result<String, String> {
        let out = spawn::command(self.manim_python())
            .args(["-I", "-c", CHECK])
            .arg(script)
            .output()
            .map_err(|e| format!("the check did not run: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).to_string());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// Runs Manim for the scene: the PNG, or the tail of its error.
    fn render(&self, work: &Path) -> Result<PathBuf, String> {
        let miktex =
            PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Programs/MiKTeX/miktex/bin/x64");
        let path = std::env::join_paths(
            std::iter::once(miktex).chain(std::env::var_os("PATH").iter().flat_map(std::env::split_paths)),
        )
        .unwrap_or_default();
        let media = work.join("media");
        let out = spawn::command(self.manim_python())
            .args(["-W", "ignore", "-m", "manim", "-r", "1920,1080", "-s", "scene.py", "Fig", "--media_dir"])
            .arg(&media)
            .args(["-v", "WARNING"])
            .current_dir(work)
            .env("PATH", path)
            .env("PYTHONIOENCODING", "utf-8")
            .output()
            .map_err(|e| format!("manim did not start: {e}"))?;
        let mut pngs = Vec::new();
        let mut dirs = vec![media];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("Fig_") && n.to_string_lossy().ends_with(".png"))
                {
                    pngs.push(p);
                }
            }
        }
        pngs.sort();
        match pngs.pop() {
            Some(p) if out.status.success() => Ok(p),
            _ => {
                let all = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
                let lines: Vec<&str> = all.trim().lines().collect();
                Err(lines[lines.len().saturating_sub(14)..].join("\n"))
            }
        }
    }

    /// Draws the figure; the path of the PNG in 	o, else in the folder of the open note, or None. log: what happens,
    /// for core.log.
    pub fn draw(&self, description: &str, to: Option<&Path>, log: &dyn Fn(&str)) -> Option<PathBuf> {
        if !self.manim_python().exists() {
            log(&format!("no Manim environment at {}", self.manim_python().display()));
            return None;
        }
        let cfg: Value = crate::config::read(&self.voice_dir.join("config.json")).unwrap_or(Value::Null);
        let system = match system_prompt(&self.voice_dir.join("draw")) {
            Ok(s) => s,
            Err(e) => {
                log(&format!("no drawing prompt: {e}"));
                return None;
            }
        };
        let root = self.state_dir.join("draw");
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%3f").to_string();
        let work = root.join(format!("fig-{stamp}"));
        std::fs::create_dir_all(&work).ok()?;
        let script = work.join("scene.py");
        let (mut code, mut error) = (String::new(), String::new());
        let retries = cfg["draw_retries"].as_u64().unwrap_or(2);
        for attempt in 0..=retries {
            let t0 = Instant::now();
            let request = if attempt == 0 {
                format!("Figure to draw:\n{description}\n")
            } else {
                format!(
                    "Figure to draw:\n{description}\n\nYour previous file:\n{code}\nIt failed with:\n{error}\n\
                     Fix it and output the whole corrected file."
                )
            };
            let answer = match ask(&cfg, &self.claude, &system, &request, &work) {
                Ok(a) => a,
                Err(e) => {
                    log(&e);
                    return None;
                }
            };
            if std::fs::write(&script, unfence(&answer)).is_err() {
                return None;
            }
            let why = match self.check(&script) {
                Ok(w) => w,
                Err(e) => {
                    log(&e);
                    return None;
                }
            };
            code = std::fs::read_to_string(&script).unwrap_or_default();
            if !why.is_empty() {
                error = format!("the file was rejected: {why}");
                log(&format!("attempt {}: {error}", attempt + 1));
                continue;
            }
            match self.render(&work) {
                Ok(png) => {
                    log(&format!("attempt {} rendered in {:.0}s", attempt + 1, t0.elapsed().as_secs_f64()));
                    let dest = to.map_or_else(|| destination(&self.state_dir), Path::to_path_buf);
                    std::fs::create_dir_all(&dest).ok()?;
                    let out = dest.join(chrono::Local::now().format("fig-%Y%m%d-%H%M%S.png").to_string());
                    std::fs::copy(&png, &out).ok()?;
                    let _ = std::fs::write(root.join("last-scene.py"), &code); // for debugging only
                    let _ = std::fs::remove_dir_all(&work);
                    return Some(out);
                }
                Err(e) => {
                    log(&format!("attempt {} failed in {:.0}s", attempt + 1, t0.elapsed().as_secs_f64()));
                    error = e;
                }
            }
        }
        log(&format!("gave up. Last error:\n{error}"));
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The drawing model has no value of its own by default: it is the model the chat answers with, and one chosen in
    /// «Инструменты» is kept (2026-12-01).
    #[test]
    fn the_drawing_model_is_the_chats_unless_one_is_chosen() {
        let chat = serde_json::json!({"brain": "claude", "model": "claude-sonnet-5-5", "draw_brain": "", "draw_model": ""});
        assert_eq!(drawer(&chat), ("claude", "claude-sonnet-5-5"));
        let chosen = serde_json::json!({"brain": "claude", "model": "claude-sonnet-5-5", "draw_brain": "", "draw_model": "opus"});
        assert_eq!(drawer(&chosen), ("claude", "opus"));
        assert_eq!(drawer(&serde_json::json!({"brain": "codex", "draw_brain": ""})).0, "codex");
        let standard: Value = serde_json::from_str(crate::config::STANDARD).unwrap();
        assert_eq!((standard["draw_brain"].as_str(), standard["draw_model"].as_str()), (Some(""), Some("")), "none by default");
    }

    #[test]
    fn cli_failure_reports_a_limit_written_to_stdout() {
        assert_eq!(failure_detail(b"You've hit your weekly limit", b""), "You've hit your weekly limit");
        assert_eq!(failure_detail(b"partial answer", b"authentication failed"), "authentication failed");
        assert!(failure_detail("x".repeat(1000).as_bytes(), b"").chars().count() <= 600);
    }

    #[test]
    fn the_prompt_is_base_memo_then_the_skill_in_order() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        std::fs::write(p.join("base.txt"), "BASE\n").unwrap();
        std::fs::write(p.join("memo.txt"), "MEMO").unwrap();
        std::fs::create_dir_all(p.join("manim_skill/rules")).unwrap();
        std::fs::write(p.join("manim_skill/SKILL.md"), "skill").unwrap();
        std::fs::write(p.join("manim_skill/rules/b.md"), "rule b").unwrap();
        std::fs::write(p.join("manim_skill/rules/a.md"), "rule a").unwrap();
        std::fs::write(p.join("manim_skill/rules/x.txt"), "not a rule").unwrap();
        assert_eq!(
            system_prompt(p).unwrap(),
            "BASE\n\nMEMO\n\nReference documentation for Manim Community Edition (use it):\n\n=== SKILL.md ===\nskill\n\n\
             === a.md ===\nrule a\n\n=== b.md ===\nrule b\n"
        );
    }

    #[test]
    fn fences_go() {
        assert_eq!(unfence("```python\r\nfrom manim import *\n```\nok"), "from manim import *\nok");
    }

    #[test]
    fn a_figure_goes_beside_the_open_note_else_to_figures() {
        let d = tempfile::tempdir().unwrap();
        let note = d.path().join("Note.md");
        std::fs::write(&note, "").unwrap();
        assert_eq!(destination(d.path()), d.path().join("figures"));
        let active = serde_json::json!({"path": note.to_string_lossy()}).to_string();
        std::fs::write(d.path().join("active.json"), active).unwrap();
        assert_eq!(destination(d.path()), d.path().join("assets").join("manim"));
        let active = serde_json::json!({"path": d.path().join("a.py").to_string_lossy()}).to_string();
        std::fs::write(d.path().join("active.json"), active).unwrap();
        assert_eq!(destination(d.path()), d.path().join("figures"));
    }

    /// The check in Manim's own Python, when it is installed.
    #[test]
    fn the_check_cleans_the_prose_and_refuses_what_touches_the_system() {
        let state = PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(".tutor-mcp");
        let draw = Draw { voice_dir: PathBuf::new(), state_dir: state, claude: PathBuf::new() };
        if !draw.manim_python().exists() {
            eprintln!("no Manim environment, skipped");
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let s = d.path().join("scene.py");
        std::fs::write(&s, "from manim import *\nclass Fig(Scene):\n    pass\nThis draws a dot.\n").unwrap();
        assert_eq!(draw.check(&s).unwrap(), "");
        assert_eq!(std::fs::read_to_string(&s).unwrap(), "from manim import *\nclass Fig(Scene):\n    pass\n");
        std::fs::write(&s, "import os\nclass Fig: pass\n").unwrap();
        assert_eq!(draw.check(&s).unwrap(), "forbidden import");
        std::fs::write(&s, "from manim import *\nclass Fig(Scene):\n    x = open('a')\n").unwrap();
        assert_eq!(draw.check(&s).unwrap(), "forbidden name open");
        std::fs::write(&s, "class Other: pass\n").unwrap();
        assert_eq!(draw.check(&s).unwrap(), "no class Fig");
    }
}
