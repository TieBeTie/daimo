//! daimo-bench <config>: a config of kind "speed" times the hot path and gates the version (bench::speed), any other
//! is the recognition bench below.
//!
//! Recognition of my recordings by the tutor's Whisper. The run is described by its config
//! (voice/bench/configs/*.json); the whisper settings are the tutor's own, from voice/config.json, on a port beside
//! the tutor's so that a running tutor is not disturbed. Writes a table to the results folder and prints it.
use std::path::{Path, PathBuf};

use asr::whisper::{Whisper, WhisperCfg};
use bench::{read_wav, takes, wer};
use serde_json::{json, Value};

const RATE: u32 = 16_000;

fn main() {
    if let Err(e) = run() {
        eprintln!("daimo-bench: {e}");
        std::process::exit(1);
    }
}

fn voice() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    exe.ancestors()
        .map(|a| a.join("voice"))
        .chain(std::iter::once(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice")))
        .find(|v| v.join("config.json").is_file())
        .ok_or("no voice folder with config.json above the exe".into())
}

fn json_file(p: &Path) -> Result<Value, String> {
    let s = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
    serde_json::from_str(&s).map_err(|e| format!("{}: {e}", p.display()))
}

fn run() -> Result<(), String> {
    let arg = std::env::args().nth(1).ok_or("usage: daimo-bench <config.json>")?;
    let v = voice()?;
    let cfg = json_file(&PathBuf::from(&arg))?;
    if cfg["kind"] == "speed" {
        return speed_run(&v, &arg);
    }
    let card_before = card_used();
    let t_load = std::time::Instant::now();
    let (mut recognize, device): (Box<dyn FnMut(&[f32]) -> Result<String, String>>, String) = match bench::engine(&cfg)? {
        bench::Engine::Whisper => {
            let tutor = json_file(&v.join("config.json"))?;
            let mut wcfg = WhisperCfg::from_config(&v, &tutor)?;
            wcfg.port += cfg["whisper_port_offset"].as_u64().ok_or("whisper_port_offset is missing")? as u16;
            // "cpu" runs the same model with the card off, to compare where it recognises
            if let Some(d) = cfg["whisper_device"].as_str() {
                wcfg.device = d.into();
            }
            // the processor may need longer than the tutor's own limit for a phrase: measured, not cut
            if let Some(s) = cfg["whisper_request_timeout_s"].as_f64() {
                wcfg.request_timeout = std::time::Duration::from_secs_f64(s);
            }
            let mut whisper = Whisper::spawn(&wcfg)?;
            (Box::new(move |audio| whisper.recognize(audio)), format!("whisper {}", wcfg.device))
        }
        bench::Engine::Parakeet { model, openvino, cache, cores, threads } => {
            let cores = asr::Cores::from_config(&cores);
            let mut parakeet = asr::Parakeet::load(&v.join(model), &v.join(openvino), &v.join(cache), cores, threads)?;
            (Box::new(move |audio| parakeet.recognize(audio)), format!("parakeet {cores:?}, {threads} threads"))
        }
        bench::Engine::CandleParakeet { model, cuda, keep } => {
            let mut parakeet = asr::CandleParakeet::load(&v.join(model), &asr::candle_device(cuda)?)?;
            if let Some(k) = keep {
                parakeet.keep(k)?;
            }
            let kept = keep.map_or("all".to_string(), |k| k.to_string());
            (Box::new(move |audio| parakeet.recognize(audio)), format!("parakeet on candle, {}, {kept} blocks kept", if cuda { "cuda" } else { "cpu" }))
        }
    };
    let load_s = t_load.elapsed().as_secs_f64();
    let (ram_loaded, card_loaded) = (ram_mb().0, card_used());
    let mut rows = Vec::new();
    let mut table = format!(
        "device {}, loaded in {load_s:.1} s\n\n| set | words | errors | WER | s per phrase | longest, s | faster than real time |\n|---|---|---|---|---|---|---|\n",
        device
    );
    for set in cfg["sets"].as_array().ok_or("sets is missing")? {
        let name = set["name"].as_str().ok_or("a set has no name")?;
        let dir = v.join(set["dir"].as_str().ok_or("a set has no dir")?);
        let list = takes(&dir, set["pattern"].as_str().unwrap_or("*.wav"), set["texts"].as_str())?;
        let (mut errors, mut words) = (0, 0);
        let (mut spent, mut heard_s, mut longest) = (0.0f64, 0.0f64, 0.0f64);
        for take in &list {
            let (audio, rate) = read_wav(&take.audio)?;
            if rate != RATE {
                return Err(format!("{}: {rate} Hz, {RATE} wanted", take.audio.display()));
            }
            let t0 = std::time::Instant::now();
            let text = recognize(&audio)?;
            let took = t0.elapsed().as_secs_f64();
            (spent, heard_s, longest) = (spent + took, heard_s + audio.len() as f64 / RATE as f64, longest.max(took));
            let (e, w) = wer(&take.truth, &text);
            (errors, words) = (errors + e, words + w);
            let file = take.audio.file_name().unwrap().to_string_lossy().to_string();
            eprintln!("{name} {file}: {e}/{w} errors | {text}");
            rows.push(json!({"set": name, "take": file, "errors": e, "words": w, "heard": text, "truth": take.truth, "seconds": took}));
        }
        let rate = 100.0 * errors as f64 / words.max(1) as f64;
        let per = spent / list.len().max(1) as f64;
        let speed = heard_s / spent.max(1e-9);
        table += &format!("| {name} | {words} | {errors} | {rate:.1} % | {per:.2} | {longest:.2} | {speed:.1}× |\n");
    }
    // the card's memory is the whole card's, before the load and after: other programs may move it too
    let card = |after: Option<u64>| match (card_before, after) {
        (Some(b), Some(a)) => format!("{:+} MiB", a as i64 - b as i64),
        _ => "unknown".into(),
    };
    let (_, ram_peak) = ram_mb();
    let memory = format!(
        "memory: RAM {ram_loaded} MB after loading, {ram_peak} MB at most; the card {} after loading, {} at the end\n\n",
        card(card_loaded),
        card(card_used())
    );
    table = memory.clone() + &table;
    let out = v.join(cfg["results"].as_str().ok_or("results is missing")?);
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let stem = Path::new(&arg).file_stem().unwrap().to_string_lossy().to_string();
    std::fs::write(out.join(format!("{stem}.json")), serde_json::to_string_pretty(&json!({"config": cfg, "memory": memory.trim(), "takes": rows})).unwrap())
        .map_err(|e| e.to_string())?;
    std::fs::write(out.join(format!("{stem}.md")), &table).map_err(|e| e.to_string())?;
    println!("{table}");
    Ok(())
}

/// The memory used on the first card, MiB.
fn card_used() -> Option<u64> {
    let out = spawn::command("nvidia-smi").args(["--query-gpu=memory.used", "--format=csv,noheader,nounits"]).output().ok()?;
    bench::card_used_mib(&String::from_utf8_lossy(&out.stdout))
}

/// This process's working set now and at its peak, MB.
fn ram_mb() -> (u64, u64) {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: c is a PROCESS_MEMORY_COUNTERS of the size it says
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    if ok == 0 {
        return (0, 0);
    }
    ((c.WorkingSetSize >> 20) as u64, (c.PeakWorkingSetSize >> 20) as u64)
}

/// The value after a flag of the command line.
fn flag_value(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn has_flag(name: &str) -> bool {
    std::env::args().any(|a| a == name)
}

/// The commit the bench was built from, "-dirty" when the working copy has changes.
fn commit() -> String {
    let git = |args: &[&str]| spawn::command("git").args(args).output().ok().filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    let head = git(&["rev-parse", "--short=12", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let dirty = git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|s| !s.is_empty());
    if dirty { format!("{head}-dirty") } else { head }
}

fn daimo_running() -> bool {
    spawn::command("tasklist").args(["/FI", "IMAGENAME eq daimo-core.exe", "/NH"]).output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("daimo-core.exe"))
}

/// Times the cases of the config, saves the run as voice/<results>/<version>.json and compares it with the version
/// before (or --against FILE). That comparison spans two days and two states of the machine, so a slower case is
/// only a suspect: the build of the version before is made from its commit and both builds are timed in turns (--ab),
/// and only a slowdown that holds there fails, with the bisect that finds its commit.
/// --case NAME times only that case; --no-save leaves the results as they are; --round-json prints the median of
/// one round of --case and nothing else (the unit of --ab); --ab EXE times --case in turns with that build. Exit 1: slower.
fn speed_run(v: &Path, config: &str) -> Result<(), String> {
    use bench::{cases, speed};
    let text = std::fs::read_to_string(config).map_err(|e| format!("{config}: {e}"))?;
    let cfg = speed::SpeedCfg::parse(&text)?;
    let only = flag_value("--case");
    if let Some(c) = only.as_ref().filter(|c| !cfg.cases.contains(c)) {
        return Err(format!("--case {c}: not among the cases of {config}"));
    }
    let names: Vec<String> = cfg.cases.iter().filter(|c| only.as_ref().is_none_or(|o| o == *c)).cloned().collect();
    if names.iter().any(|n| cases::HEAVY.contains(&n.as_str())) && daimo_running() {
        return Err("a heavy case loads a recogniser: close Daimo (F9 and exit) first, it froze once beside such a run".into());
    }
    let mut made: Vec<(String, Box<dyn cases::Case>)> = names.iter().map(|n| Ok((n.clone(), cases::make(n, v)?))).collect::<Result<_, String>>()?;
    let mut round_of = |name: &str, made: &mut Vec<(String, Box<dyn cases::Case>)>| -> Result<f64, String> {
        let case = &mut made.iter_mut().find(|(n, _)| n == name).ok_or("no such case")?.1;
        Ok(speed::median(&cases::measure(case.as_mut(), cfg.warmup, cfg.repeats, cfg.min_sample_s)?))
    };
    if has_flag("--round-json") {
        let name = only.ok_or("--round-json needs --case")?;
        println!("{}", round_of(&name, &mut made)?);
        return Ok(());
    }
    if let Some(exe) = flag_value("--ab") {
        let name = only.ok_or("--ab needs --case")?;
        drop(made);
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let rows = ab_rows(&cfg, config, &name, Path::new(&exe), &me)?;
        println!("{}", speed::table(&run_named("before", &exe), &run_named("now", "this build"), &rows));
        if rows.iter().any(|r| r.change == speed::Change::Slower) {
            std::process::exit(1);
        }
        return Ok(());
    }
    let mut now = speed::Run { version: env!("CARGO_PKG_VERSION").into(), commit: commit(), cases: Default::default() };
    for (round, name) in speed::schedule(&names, cfg.rounds) {
        let m = round_of(&name, &mut made)?;
        now.cases.entry(name.clone()).or_default().push(m);
        eprintln!("round {} of {}: {name} {:.4} ms", round + 1, cfg.rounds, m * 1e3);
    }
    drop(made);
    let dir = v.join(&cfg.results);
    let before_file = match flag_value("--against") {
        Some(f) => Some(PathBuf::from(f)),
        None => speed::previous(&dir, &now.version),
    };
    if !has_flag("--no-save") {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let out = dir.join(format!("{}.json", now.version));
        std::fs::write(&out, serde_json::to_string_pretty(&now).unwrap()).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    let Some(before_file) = before_file else {
        println!("{}: the first run, nothing to compare with", now.version);
        return Ok(());
    };
    let before: speed::Run = serde_json::from_str(&std::fs::read_to_string(&before_file).map_err(|e| format!("{}: {e}", before_file.display()))?)
        .map_err(|e| format!("{}: {e}", before_file.display()))?;
    let rows = speed::compare(&before, &now, &cfg);
    println!("{}", speed::table(&before, &now, &rows));
    let suspects: Vec<String> = rows.iter().filter(|r| r.change == speed::Change::Slower).map(|r| r.case.clone()).collect();
    if suspects.is_empty() {
        return Ok(());
    }
    // the suspects again, the two builds in turns on this machine now
    let before_exe = build_at(&before.commit)?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut failed = false;
    for case in &suspects {
        let rows = ab_rows(&cfg, config, case, &before_exe, &me)?;
        println!("{case}, in turns with the build of {}:\n{}", before.commit, speed::table(&before, &now, &rows));
        if rows.iter().any(|r| r.change == speed::Change::Slower) {
            failed = true;
            println!("{case} is slower; its commit: {}", speed::bisect_line(&before, &now, case, config, &before_exe.display().to_string()));
        } else {
            println!("{case}: not slower in turns, the stored run was a drift of the machine");
        }
    }
    if failed {
        std::process::exit(1);
    }
    Ok(())
}

fn run_named(version: &str, commit: &str) -> bench::speed::Run {
    bench::speed::Run { version: version.into(), commit: commit.into(), cases: Default::default() }
}

/// `case` timed in turns by the two builds, one round per process, and compared.
fn ab_rows(cfg: &bench::speed::SpeedCfg, config: &str, case: &str, before: &Path, now: &Path) -> Result<Vec<bench::speed::Row>, String> {
    let config = std::fs::canonicalize(config).map_err(|e| format!("{config}: {e}"))?;
    let round = |exe: &Path| -> Result<f64, String> {
        let o = spawn::command(exe).arg(&config).args(["--case", case, "--round-json", "--no-save"]).output()
            .map_err(|e| format!("{}: {e}", exe.display()))?;
        if !o.status.success() {
            return Err(format!("{}: {}", exe.display(), String::from_utf8_lossy(&o.stderr).trim()));
        }
        String::from_utf8_lossy(&o.stdout).trim().parse::<f64>().map_err(|e| format!("{}: {e}", exe.display()))
    };
    let (a, b) = bench::speed::ab(cfg.rounds, || round(before), || round(now))?;
    let one = |v: Vec<f64>| run_cases(case, v);
    Ok(bench::speed::compare(&one(a), &one(b), cfg))
}

fn run_cases(case: &str, v: Vec<f64>) -> bench::speed::Run {
    let mut r = run_named("", "");
    r.cases.insert(case.into(), v);
    r
}

/// The daimo-bench of a commit, built once in a worktree of its own beside the target folder; reused when there.
fn build_at(commit: &str) -> Result<PathBuf, String> {
    if commit.ends_with("-dirty") || commit == "unknown" {
        return Err(format!("the version before was timed at {commit}, which no commit holds: its build cannot be made again"));
    }
    let core = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tree = core.join("target/bench-before").join(commit);
    let exe = tree.join("core/target/release/daimo-bench.exe");
    if exe.is_file() {
        return Ok(exe);
    }
    let git = |args: &[&str]| -> Result<(), String> {
        let s = spawn::command("git").args(args).current_dir(&core).status().map_err(|e| e.to_string())?;
        s.success().then_some(()).ok_or_else(|| format!("git {}: {s}", args.join(" ")))
    };
    if !tree.is_dir() {
        git(&["worktree", "add", "--detach", &tree.display().to_string(), commit])?;
    }
    eprintln!("building daimo-bench of {commit} in {}", tree.display());
    let s = spawn::command("cargo").args(["build", "--release", "-p", "bench", "--bin", "daimo-bench"])
        .current_dir(tree.join("core")).status().map_err(|e| e.to_string())?;
    if !s.success() || !exe.is_file() {
        return Err(format!("the build of {commit} failed: {s}"));
    }
    Ok(exe)
}
