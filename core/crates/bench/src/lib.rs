//! What a recognition bench needs besides the recognizer: the takes of a set with their reference texts, and the
//! word error rate.
pub mod cases;
pub mod speed;

use std::path::{Path, PathBuf};

/// One recording and what was said in it.
pub struct Take {
    pub audio: PathBuf,
    pub truth: String,
}

/// The recogniser a bench runs (config key engine). Parakeet's folders are under voice/: the model, OpenVINO's
/// libraries and the cache of its compiled encoder.
#[derive(Debug, PartialEq)]
pub enum Engine {
    Whisper,
    /// cores: as cpu_stt_cores of the tutor's config (PCORE_ONLY, ECORE_ONLY, ANY_CORE)
    Parakeet { model: PathBuf, openvino: PathBuf, cache: PathBuf, cores: String, threads: u32 },
    /// The same model on candle, from its safetensors, on the processor or the card; keep: the encoder blocks held
    /// loaded between phrases (all when not given), the others read for each phrase
    CandleParakeet { model: PathBuf, cuda: bool, keep: Option<usize> },
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CandleCfg {
    model: PathBuf,
    device: String,
    keep: Option<usize>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ParakeetCfg {
    model: PathBuf,
    openvino: PathBuf,
    cache: PathBuf,
    cores: String,
    threads: u32,
}

/// The engine a bench config names; none, an unknown one or Parakeet without its folders is refused.
pub fn engine(cfg: &serde_json::Value) -> Result<Engine, String> {
    match cfg["engine"].as_str() {
        Some("whisper") => Ok(Engine::Whisper),
        Some("parakeet") => {
            let p: ParakeetCfg = serde_json::from_value(cfg["parakeet"].clone()).map_err(|e| format!("parakeet: {e}"))?;
            Ok(Engine::Parakeet { model: p.model, openvino: p.openvino, cache: p.cache, cores: p.cores, threads: p.threads })
        }
        Some("parakeet-candle") => {
            let p: CandleCfg = serde_json::from_value(cfg["parakeet_candle"].clone()).map_err(|e| format!("parakeet_candle: {e}"))?;
            let cuda = match p.device.as_str() {
                "cpu" => false,
                "cuda" => true,
                d => return Err(format!("parakeet_candle: device cpu or cuda, not {d}")),
            };
            Ok(Engine::CandleParakeet { model: p.model, cuda, keep: p.keep })
        }
        other => Err(format!("engine: whisper, parakeet or parakeet-candle, not {other:?}")),
    }
}

/// The memory used on the first card, in MiB, from `nvidia-smi --query-gpu=memory.used --format=csv,noheader,nounits`.
pub fn card_used_mib(out: &str) -> Option<u64> {
    out.lines().next()?.trim().parse().ok()
}

/// Words for the error count: lower case, letters and digits only.
pub fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// Word errors by Levenshtein distance over words, and the number of words in the truth.
pub fn wer(truth: &str, got: &str) -> (usize, usize) {
    let (a, b) = (words(truth), words(got));
    let mut d: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut prev = d[0];
        d[0] = i;
        for j in 1..=b.len() {
            let cur = d[j];
            d[j] = (prev + usize::from(a[i - 1] != b[j - 1])).min(d[j] + 1).min(d[j - 1] + 1);
            prev = cur;
        }
    }
    (d[b.len()], a.len())
}

/// Whether a file name fits a pattern with at most one `*`.
pub fn fits(name: &str, pattern: &str) -> bool {
    match pattern.split_once('*') {
        None => name == pattern,
        Some((head, tail)) => name.len() >= head.len() + tail.len() && name.starts_with(head) && name.ends_with(tail),
    }
}

/// The reference text of `name` in a texts.md: the paragraph under the line that starts with the file name, with
/// the pause marks "..." taken out.
pub fn truth_in_texts(texts: &str, name: &str) -> Option<String> {
    let mut lines = texts.lines().skip_while(|l| !l.starts_with(name));
    lines.next()?;
    let para: Vec<&str> = lines.take_while(|l| !l.trim().is_empty()).collect();
    (!para.is_empty()).then(|| para.join(" ").replace("...", " "))
}

/// The takes of a set: the files of `dir` that fit `pattern`, in name order, each with its text from the `.txt`
/// beside it, or from `texts` (a texts.md in `dir`) when given.
pub fn takes(dir: &Path, pattern: &str, texts: Option<&str>) -> Result<Vec<Take>, String> {
    let shown = |e: std::io::Error| format!("{}: {e}", dir.display());
    let md = texts.map(|t| std::fs::read_to_string(dir.join(t)).map_err(shown)).transpose()?;
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map_err(shown)?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| fits(n, pattern))
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|name| {
            let audio = dir.join(&name);
            let truth = match &md {
                Some(md) => truth_in_texts(md, &name).ok_or(format!("{name}: no text in {}", texts.unwrap()))?,
                None => std::fs::read_to_string(audio.with_extension("txt")).map_err(|e| format!("{name}: {e}"))?,
            };
            Ok(Take { audio, truth: truth.trim().to_string() })
        })
        .collect()
}

/// Mono 16-bit PCM wav as floats, with its rate.
pub fn read_wav(p: &Path) -> Result<(Vec<f32>, u32), String> {
    let b = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let mut at = 12;
    let (mut rate, mut channels, mut bits) = (0u32, 0u16, 0u16);
    while at + 8 <= b.len() {
        let id = &b[at..at + 4];
        let size = u32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &b[at + 8..(at + 8 + size).min(b.len())];
        if id == b"fmt " {
            channels = u16::from_le_bytes([body[2], body[3]]);
            rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            bits = u16::from_le_bytes([body[14], body[15]]);
        } else if id == b"data" {
            if channels != 1 || bits != 16 {
                return Err(format!("{}: {channels} channels of {bits} bits, mono 16-bit wanted", p.display()));
            }
            return Ok((body.chunks_exact(2).map(|x| f32::from(i16::from_le_bytes([x[0], x[1]])) / 32768.0).collect(), rate));
        }
        at += 8 + size + (size & 1);
    }
    Err(format!("{}: no data", p.display()))
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn errors_are_counted_over_words_whatever_the_case_and_marks() {
        assert_eq!(wer("Открой block.py, пожалуйста.", "открой block py пожалуйста"), (0, 4));
        assert_eq!(wer("a b c d", "a x c"), (2, 4), "one substitution and one deletion");
        assert_eq!(wer("a b", "a b c"), (1, 2), "one insertion");
    }

    /// A recognition bench names its engine: Whisper, or Parakeet with its folders under voice/; none is refused.
    #[test]
    fn the_card_memory_is_read_from_nvidia_smi() {
        assert_eq!(card_used_mib("280\n"), Some(280));
        assert_eq!(card_used_mib("1024\r\n512\n"), Some(1024), "the first card");
        assert_eq!(card_used_mib("[N/A]\n"), None);
        assert_eq!(card_used_mib(""), None);
    }

    #[test]
    fn a_bench_names_its_engine() {
        let whisper = serde_json::json!({"engine": "whisper"});
        assert_eq!(engine(&whisper).unwrap(), Engine::Whisper);
        let parakeet = serde_json::json!({"engine": "parakeet", "parakeet": {"model": "m", "openvino": "o", "cache": "c", "cores": "ANY_CORE", "threads": 4}});
        assert_eq!(
            engine(&parakeet).unwrap(),
            Engine::Parakeet { model: "m".into(), openvino: "o".into(), cache: "c".into(), cores: "ANY_CORE".into(), threads: 4 }
        );
        let candle = serde_json::json!({"engine": "parakeet-candle", "parakeet_candle": {"model": "m", "device": "cuda"}});
        assert_eq!(engine(&candle).unwrap(), Engine::CandleParakeet { model: "m".into(), cuda: true, keep: None });
        let some = serde_json::json!({"engine": "parakeet-candle", "parakeet_candle": {"model": "m", "device": "cpu", "keep": 4}});
        assert_eq!(engine(&some).unwrap(), Engine::CandleParakeet { model: "m".into(), cuda: false, keep: Some(4) });
        assert!(engine(&serde_json::json!({"engine": "parakeet-candle", "parakeet_candle": {"model": "m", "device": "gpu"}})).is_err(), "cpu or cuda");
        assert!(engine(&serde_json::json!({})).is_err(), "no engine named");
        assert!(engine(&serde_json::json!({"engine": "parakeet"})).is_err(), "parakeet without its folders");
        assert!(engine(&serde_json::json!({"engine": "other"})).is_err());
    }

    #[test]
    fn one_star_stands_for_any_middle() {
        assert!(fits("p3.wav", "p*.wav"));
        assert!(!fits("p3.m4a", "p*.wav"));
        assert!(!fits("x.wav", "p*.wav"));
        assert!(fits("01.wav", "*.wav"));
        assert!(fits("a.wav", "a.wav"));
    }

    #[test]
    fn the_text_of_a_take_is_the_paragraph_under_its_name() {
        let md = "# title\n\np1.wav (ru)\nFirst line\nsecond line.\n\np2.wav (pauses)\nOpen... and find.\n";
        assert_eq!(truth_in_texts(md, "p1.wav").unwrap(), "First line second line.");
        assert_eq!(truth_in_texts(md, "p2.wav").unwrap(), "Open  and find.");
        assert!(truth_in_texts(md, "p3.wav").is_none());
    }
}
