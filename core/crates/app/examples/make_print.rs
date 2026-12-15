//! Makes my voice print ahead of the first F9, in the cache the core reads (~/.tutor-mcp/voice-print.json), from the
//! takes that config.json speaker_takes names. The core makes the same print itself when the cache is missing or was
//! made from other takes; this only saves that wait.
//!   cargo run --release -p app --example make_print

use std::path::{Path, PathBuf};

use asr::speaker::{mean_print, VoicePrint};

fn files(dir: &Path, parts: &[&str]) -> Vec<PathBuf> {
    let Some((part, rest)) = parts.split_first() else { return vec![dir.to_path_buf()] };
    let Some(end) = part.strip_prefix('*') else { return files(&dir.join(part), rest) };
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|r| r.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    out.retain(|p| (if rest.is_empty() { p.is_file() } else { p.is_dir() }) && p.to_string_lossy().ends_with(end));
    out.sort();
    out.iter().flat_map(|p| files(p, rest)).collect()
}

fn main() {
    let voice = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice").canonicalize().unwrap();
    let cfg: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(voice.join("config.json")).unwrap()).unwrap();
    let takes = cfg["speaker_takes"].as_str().expect("config.json: \"speaker_takes\" is missing");
    let mut vp =
        VoicePrint::load(&voice.join("models/speaker/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx")).unwrap();
    let parts: Vec<&str> = takes.split('/').filter(|p| !p.is_empty()).collect();
    let prints: Vec<Vec<f32>> = files(&voice, &parts)
        .iter()
        .filter_map(|f| {
            let bytes = std::fs::read(f).ok()?;
            let a: Vec<f32> = bytes
                .get(44..)?
                .chunks_exact(2)
                .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0)
                .collect();
            vp.print(&a).ok().flatten()
        })
        .collect();
    assert!(!prints.is_empty(), "no takes in {takes}");
    let cache = PathBuf::from(std::env::var("USERPROFILE").unwrap()).join(".tutor-mcp/voice-print.json");
    std::fs::write(&cache, serde_json::json!({"takes": takes, "print": mean_print(&prints)}).to_string()).unwrap();
    println!("my print of {} phrases ({takes}) in {}", prints.len(), cache.display());
}
