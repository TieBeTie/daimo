//! One start of the engine, measured: the start (the port answers, the model is on the card), then the warm-up on
//! silence, which on a card without SASS of its own makes the driver compile the kernels before the first phrase.
//! The journal gets `stt_load` with numbers only: the times and the size of the JIT cache folder before and after,
//! so the author sees whether the cache was hit (it holds kernels and nothing new was compiled).

use std::path::Path;
use std::time::Instant;

use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq)]
pub struct LoadFacts {
    pub start_s: f64,
    /// None: the engine has no warm-up
    pub warmup_s: Option<f64>,
    pub warmed: bool,
    /// bytes of the CUDA JIT cache folder before the start and after the warm-up; None without a folder of its own
    pub cache_before: Option<u64>,
    pub cache_after: Option<u64>,
}

impl LoadFacts {
    /// What the person waits for at a load: the start and the warm-up, s.
    pub fn cost_s(&self) -> f64 {
        self.start_s + self.warmup_s.unwrap_or(0.0)
    }

    pub fn fields(&self) -> Value {
        let ms = |s: f64| (s * 1000.0).round();
        let mut f = json!({"start_ms": ms(self.start_s), "warmed": self.warmed});
        if let Some(w) = self.warmup_s {
            f["warmup_ms"] = json!(ms(w));
        }
        if let (Some(before), Some(after)) = (self.cache_before, self.cache_after) {
            f["cache_before_bytes"] = json!(before);
            f["cache_after_bytes"] = json!(after);
            f["cache_grew"] = json!(after > before);
            f["cache_hit"] = json!(before > 0 && after == before);
        }
        f
    }
}

/// Starts the engine with `start`, warms it with `warm`, measures both and the folder `cache`. A failed warm-up is
/// not a failed start: the engine stays, `warmed` says it.
pub fn measured<E>(
    start: impl FnOnce() -> Result<E, String>,
    warm: impl FnOnce(&mut E) -> Option<Result<(), String>>,
    cache: Option<&Path>,
) -> Result<(E, LoadFacts), String> {
    let cache_before = cache.map(crate::local_models::folder_bytes);
    let t0 = Instant::now();
    let mut engine = start()?;
    let start_s = t0.elapsed().as_secs_f64();
    let t1 = Instant::now();
    let warmed = warm(&mut engine);
    let warmup_s = warmed.as_ref().map(|_| t1.elapsed().as_secs_f64());
    if let Some(Err(e)) = &warmed {
        crate::log::say_log("stt", &format!("warm-up failed: {e}"));
    }
    let facts = LoadFacts {
        start_s,
        warmup_s,
        warmed: matches!(warmed, Some(Ok(()))),
        cache_before,
        cache_after: cache.map(crate::local_models::folder_bytes),
    };
    Ok((engine, facts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A fake engine whose warm-up compiles: the cache folder grows, the warm-up is timed apart from the start, the
    /// journal gets numbers only. The next start finds the kernels: nothing grows, the cache was hit.
    #[test]
    fn a_start_is_measured_with_its_warm_up_and_the_jit_cache() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cuda-cache/whisper");
        let start = || {
            std::thread::sleep(Duration::from_millis(20));
            Ok::<_, String>(7u32)
        };
        let compile = |_: &mut u32| {
            std::fs::create_dir_all(cache.join("0")).unwrap();
            std::fs::write(cache.join("0/kernel"), [0u8; 100]).unwrap();
            std::thread::sleep(Duration::from_millis(30));
            Some(Ok(()))
        };
        let (engine, facts) = measured(start, compile, Some(&cache)).unwrap();
        assert_eq!(engine, 7);
        assert!(facts.start_s >= 0.02 && facts.warmup_s.unwrap() >= 0.03, "{facts:?}");
        assert!((facts.cost_s() - facts.start_s - facts.warmup_s.unwrap()).abs() < 1e-9);
        assert_eq!((facts.cache_before, facts.cache_after, facts.warmed), (Some(0), Some(100), true));
        let fields = facts.fields();
        assert_eq!((fields["cache_grew"].as_bool(), fields["cache_hit"].as_bool()), (Some(true), Some(false)));
        assert_eq!(crate::journal::kept(crate::journal::Share::Numbers, fields.clone()).unwrap(), fields, "numbers only");

        let (_, again) = measured(|| Ok::<_, String>(8u32), |_| Some(Ok(())), Some(&cache)).unwrap();
        assert_eq!(again.fields()["cache_hit"].as_bool(), Some(true));

        let (_, failed) = measured(|| Ok::<_, String>(9u32), |_| Some(Err("timeout".into())), None).unwrap();
        assert!(!failed.warmed, "the engine stays, the warm-up is said to have failed");
        assert!(failed.fields().get("cache_hit").is_none());
        let (_, parakeet) = measured(|| Ok::<_, String>(1u32), |_| None, None).unwrap();
        assert_eq!((parakeet.warmup_s, parakeet.fields().get("warmup_ms")), (None, None));
        assert!(measured(|| Err::<u32, _>("no exe".to_string()), |_| Some(Ok(())), None).is_err());
    }
}
