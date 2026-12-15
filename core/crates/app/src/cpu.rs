//! Which cores recognition on the processor runs on, and with how many threads, from the processor itself
//! (config.json cpu_stt_threads, cpu_stt_cores, cpu_stt_cores_live: "auto", or a value that overrides it).

/// The physical cores of the processor by their kind: on a hybrid processor (Intel 12th generation and later) the fast
/// ones have the higher efficiency class; elsewhere every core is of one kind and counts as fast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Topology {
    pub fast: usize,
    pub slow: usize,
}

/// Where the encoder runs: with Live off and on, and its threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    pub cores: asr::Cores,
    pub cores_live: asr::Cores,
    pub threads: u32,
}

/// One thread on each fast core; on a hybrid processor the slow cores are left to Live's neighbours when Live is off,
/// and taken by recognition when Live needs the fast ones.
pub fn plan(t: &Topology) -> Plan {
    if t.fast > 0 && t.slow > 0 {
        Plan { cores: asr::Cores::Fast, cores_live: asr::Cores::Slow, threads: t.fast as u32 }
    } else {
        Plan { cores: asr::Cores::Any, cores_live: asr::Cores::Any, threads: (t.fast + t.slow).max(1) as u32 }
    }
}

/// The plan of the config: "auto" (or nothing) takes the processor's own plan, a value overrides it. With no
/// topology known, every core and one thread less than the logical processors.
pub fn resolve(threads: &serde_json::Value, cores: &str, cores_live: &str, t: Option<Topology>) -> Plan {
    let own = t.map(|t| plan(&t)).unwrap_or_else(|| {
        let n = std::thread::available_parallelism().map_or(1, |n| n.get()) as u32;
        Plan { cores: asr::Cores::Any, cores_live: asr::Cores::Any, threads: n.saturating_sub(1).max(1) }
    });
    let pick = |s: &str, own: asr::Cores| if s == "auto" || s.is_empty() { own } else { asr::Cores::from_config(s) };
    Plan {
        cores: pick(cores, own.cores),
        cores_live: pick(cores_live, own.cores_live),
        threads: threads.as_u64().map_or(own.threads, |n| n as u32),
    }
}

/// The cores of this processor, as Windows reports them.
#[cfg(windows)]
pub fn detect() -> Option<Topology> {
    use windows_sys::Win32::System::SystemInformation::{
        GetLogicalProcessorInformationEx, RelationProcessorCore, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    };
    let mut len = 0u32;
    // SAFETY: the first call only asks for the size; the buffer of the second has that size
    unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, std::ptr::null_mut(), &mut len) };
    let mut buf = vec![0u8; len as usize];
    let ok = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, buf.as_mut_ptr().cast(), &mut len) };
    if ok == 0 {
        return None;
    }
    let mut classes = Vec::new();
    let mut at = 0usize;
    while at < len as usize {
        // SAFETY: each record lies inside the buffer and says its own size
        let rec = unsafe { &*(buf.as_ptr().add(at) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX) };
        classes.push(unsafe { rec.Anonymous.Processor.EfficiencyClass });
        at += rec.Size as usize;
    }
    let top = *classes.iter().max()?;
    let fast = classes.iter().filter(|&&c| c == top).count();
    Some(Topology { fast, slow: classes.len() - fast })
}

#[cfg(not(windows))]
pub fn detect() -> Option<Topology> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hybrid_processor_recognises_on_its_fast_cores_and_leaves_them_to_live() {
        let p = plan(&Topology { fast: 4, slow: 4 });
        assert_eq!(p, Plan { cores: asr::Cores::Fast, cores_live: asr::Cores::Slow, threads: 4 }, "the i5-12450H of the author");
        let p = plan(&Topology { fast: 6, slow: 8 });
        assert_eq!(p.threads, 6);
    }

    #[test]
    fn a_processor_of_one_kind_of_core_uses_them_all() {
        let p = plan(&Topology { fast: 8, slow: 0 });
        assert_eq!(p, Plan { cores: asr::Cores::Any, cores_live: asr::Cores::Any, threads: 8 });
    }

    #[test]
    fn auto_takes_the_processors_plan_and_a_value_overrides_it() {
        let hybrid = Some(Topology { fast: 4, slow: 4 });
        let auto = serde_json::json!("auto");
        assert_eq!(resolve(&auto, "auto", "auto", hybrid), plan(&hybrid.unwrap()));
        let p = resolve(&serde_json::json!(2), "ANY_CORE", "auto", hybrid);
        assert_eq!((p.threads, p.cores, p.cores_live), (2, asr::Cores::Any, asr::Cores::Slow));
        let unknown = resolve(&auto, "auto", "auto", None);
        assert_eq!((unknown.cores, unknown.cores_live), (asr::Cores::Any, asr::Cores::Any), "no topology: every core");
    }

    #[test]
    fn this_processor_has_cores() {
        let t = detect().expect("Windows reports the cores");
        eprintln!("this processor: {t:?}, plan {:?}", plan(&t));
        assert!(t.fast > 0, "{t:?}");
    }
}
