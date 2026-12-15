//! Daimo's models under one scheduler, offload's preloading (one rule for every model: offload/src/planner.rs).
//!
//! Each model that loads in this process is a unit (config.json `preload.units`, the name and the pool it lives in:
//! RAM or the card). Its bytes are the size of its folder on disk, measured at the start. Its owner (the voice, the
//! recogniser's thread, formula) registers its own load and unload; a use goes through `wait`, F9 off through
//! `Event::Off`, and a moment that announces a use (a sentence soon to come, the start of speech) through a signal,
//! whose delay to the use the planner learns. When a model leaves and comes back is offload's decision alone: the
//! pauses between uses, the load time measured, the headroom of its pool above the reserve and the rent of memory.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use offload::keep::Keeps;
use offload::owners::{Owner, Owners};
use offload::planner::UnitCfg;
use offload::run::{Notifier, Offload, RunCfg};
use serde::Deserialize;

/// Where a model lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pool {
    Ram,
    Card,
}

impl Pool {
    /// The pool's index in offload: RAM 0, the card 1 (the order of `rent_s_per_gib`).
    pub fn index(self) -> usize {
        match self {
            Pool::Ram => 0,
            Pool::Card => 1,
        }
    }
}

/// One number for each pool.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerPool {
    pub ram: f64,
    pub card: f64,
}

/// config.json `preload`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreloadCfg {
    /// the scheduler and its planner; `plan.rent_s_per_gib` is [RAM, card]
    pub run: RunCfg,
    /// the share of each pool left to everything else
    pub reserve_fraction: PerPool,
    /// the models that load in this process, by name, and their pool
    pub units: BTreeMap<String, Pool>,
}

impl PreloadCfg {
    pub fn validate(&self) -> Result<(), String> {
        self.run.validate()?;
        for f in [self.reserve_fraction.ram, self.reserve_fraction.card] {
            if !(0.0..1.0).contains(&f) {
                return Err(format!("preload.reserve_fraction must be in [0, 1), got {f}"));
            }
        }
        if self.run.plan.rent_s_per_gib.len() != 2 {
            return Err("preload.run.plan.rent_s_per_gib is [RAM, card]: two numbers".into());
        }
        Ok(())
    }
}

/// Moments that announce a use: the planner learns how long after each the model is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Signal {
    /// a message went to the model or it uses a tool: a sentence is soon to come (the voice's `warm`)
    SentenceSoon = 1,
    /// the voice detector heard the start of speech: a phrase to recognise is coming
    SpeechStart = 2,
}

impl Signal {
    /// Its name in the journal.
    pub fn name(kind: u32) -> &'static str {
        match kind {
            1 => "sentence_soon",
            2 => "speech_start",
            _ => "unknown",
        }
    }
}

/// The units as the journal names them: name, pool and megabytes of each.
struct Table {
    names: Vec<String>,
    pools: Vec<Pool>,
    bytes: Vec<u64>,
}

/// The last signal before a step and its age in seconds, on the step's line.
fn after_signal(line: &mut serde_json::Value, signal: Option<(u32, f64)>) {
    if let Some((kind, age)) = signal {
        line["signal"] = Signal::name(kind).into();
        line[format!("after_{}_s", Signal::name(kind))] = ((age * 1000.0).round() / 1000.0).into();
    }
}

impl Table {
    /// One fact of the scheduler as a line of the journal (kind "preload"): megabytes and seconds. Each name is also
    /// the key of a yes or of a number, so that it stays when only numbers are shared (journal::kept).
    fn line(&self, fact: offload::run::Fact) -> serde_json::Value {
        use offload::run::{By, Fact, Why};
        const MB: isize = 1 << 20;
        let ms = |s: f64| (s * 1000.0).round() / 1000.0;
        let (step, unit) = match fact {
            Fact::Loaded { unit, .. } => ("loaded", unit),
            Fact::Failed { unit, .. } => ("failed", unit),
            Fact::Unloaded { unit, .. } => ("unloaded", unit),
            Fact::Used { unit, .. } => ("used", unit),
            Fact::Released { unit, .. } => ("released", unit),
        };
        let name = self.names.get(unit).map_or("?", String::as_str);
        let mut line = serde_json::json!({
            "step": step,
            step: true,
            "unit": name,
            name: true,
            "pool": match self.pools.get(unit) { Some(Pool::Card) => "card", _ => "ram" },
            "mb": self.bytes.get(unit).copied().unwrap_or(0) >> 20,
        });
        let more = match fact {
            Fact::Loaded { took_s, headroom, by, signal, .. } => {
                let by = match by {
                    By::Use => "use",
                    By::Prefetch => "prefetch",
                    By::Plan => "plan",
                };
                let mut loaded = serde_json::json!({"took_s": ms(took_s), "headroom_mb": headroom / MB, "by": by, format!("by_{by}"): true});
                after_signal(&mut loaded, signal);
                loaded
            }
            Fact::Failed { took_s, .. } => serde_json::json!({"took_s": ms(took_s)}),
            Fact::Released { held_s, .. } => serde_json::json!({"held_s": ms(held_s)}),
            Fact::Unloaded { why, headroom, .. } => {
                let why = match why {
                    Why::Off => "off",
                    Why::Short => "short",
                    Why::Plan => "plan",
                };
                serde_json::json!({"why": why, format!("why_{why}"): true, "headroom_mb": headroom / MB})
            }
            Fact::Used { ready, wait_s, signal, .. } => {
                let mut used = serde_json::json!({"ready": ready, "wait_s": ms(wait_s)});
                after_signal(&mut used, signal);
                used
            }
        };
        if let (Some(line), serde_json::Value::Object(more)) = (line.as_object_mut(), more) {
            line.extend(more);
        }
        line
    }
}

/// The headroom of RAM above `fraction` of it, now (0 when it cannot be read).
fn ram_headroom(fraction: f64) -> isize {
    offload::budget::physical_ram().map_or(0, |(total, free)| free as isize - (total as f64 * fraction) as isize)
}

pub struct Preload {
    off: Offload,
    owners: Arc<Owners>,
    table: Arc<Table>,
    keeps: Arc<Keeps>,
}

/// What a model's user holds: its own ring into the scheduler and the model's unit.
pub struct Uses {
    pub notifier: Mutex<Notifier>,
    pub unit: usize,
    keeps: Arc<Keeps>,
}

impl Uses {
    /// Keeps the model in memory whatever the plan, until `release`: loads it when it is not there (blocking while
    /// it loads). A release that comes meanwhile wins: then nothing is kept, and the answer is false.
    pub fn keep(&self, batch: u64) -> Result<bool, String> {
        self.keeps.want(self.unit);
        self.keeps.hold(self.unit, batch)
    }

    /// Lets the model go: the plan decides on it again.
    pub fn release(&self) {
        self.keeps.release(self.unit);
    }
}

impl Preload {
    /// The scheduler over the units of `cfg`, each with the bytes `bytes` gives for its name (0 when unknown).
    /// `card`: the card's room for the models now, bytes (gpu::card_headroom), below zero when one must leave. It is
    /// called on the scheduler's thread at each plan: it must not block, least of all on a lock a load holds.
    pub fn start(
        cfg: &PreloadCfg,
        bytes: impl Fn(&str) -> u64,
        card: impl Fn() -> isize + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::run(cfg, bytes, card, None)
    }

    /// `start`, and `told` gets each load, unload and use of a model as a line for the journal (`Table::line`). It is
    /// called on the scheduler's thread and inside a use: it must not block.
    pub fn start_told(
        cfg: &PreloadCfg,
        bytes: impl Fn(&str) -> u64,
        card: impl Fn() -> isize + Send + Sync + 'static,
        told: impl Fn(serde_json::Value) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::run(cfg, bytes, card, Some(Box::new(told)))
    }

    fn run(
        cfg: &PreloadCfg,
        bytes: impl Fn(&str) -> u64,
        card: impl Fn() -> isize + Send + Sync + 'static,
        told: Option<Box<dyn Fn(serde_json::Value) + Send + Sync>>,
    ) -> Result<Self, String> {
        cfg.validate()?;
        let table = Arc::new(Table {
            names: cfg.units.keys().cloned().collect(),
            pools: cfg.units.values().copied().collect(),
            bytes: cfg.units.keys().map(|name| bytes(name)).collect(),
        });
        let names = &table.names;
        let units = table.pools.iter().zip(&table.bytes).map(|(pool, &b)| UnitCfg { bytes: b as usize, pool: pool.index(), head: None }).collect();
        let ram = cfg.reserve_fraction.ram;
        let owners = Arc::new(Owners::new(
            names.len(),
            vec![
                Box::new(move || ram_headroom(ram)),
                Box::new(card),
            ],
        ));
        let off = match told {
            Some(told) => {
                let t = table.clone();
                Offload::start_observed(cfg.run.clone(), units, owners.clone(), Arc::new(move |fact| told(t.line(fact))))?
            }
            None => Offload::start(cfg.run.clone(), units, owners.clone())?,
        };
        let keeps = Arc::new(off.keeps());
        Ok(Self { off, owners, table, keeps })
    }

    pub fn unit(&self, name: &str) -> Option<usize> {
        self.table.names.iter().position(|n| n == name)
    }

    #[cfg(test)]
    fn line(&self, fact: offload::run::Fact) -> serde_json::Value {
        self.table.line(fact)
    }

    /// The owner of the model `name`: its load and unload, run on the scheduler's loader threads.
    pub fn own(&self, name: &str, owner: Owner) -> Result<(), String> {
        let unit = self.unit(name).ok_or_else(|| format!("preload.units has no model {name}"))?;
        self.owners.own(unit, owner)
    }

    /// A user of the model `name`, with a ring of its own. None when `preload.units` does not name it.
    pub fn uses(&self, name: &str) -> Option<Uses> {
        Some(Uses { unit: self.unit(name)?, notifier: Mutex::new(self.off.notifier()), keeps: self.keeps.clone() })
    }

    /// The holds of the models (offload::keep): the one way to keep a model in memory whatever the plan, by its unit.
    pub fn keeps(&self) -> Arc<Keeps> {
        self.keeps.clone()
    }

    /// A ring of its own into the scheduler, for one thread (or one lock) of users.
    pub fn notifier(&self) -> Notifier {
        self.off.notifier()
    }

    pub fn resident(&self, name: &str) -> bool {
        self.unit(name).is_some_and(|u| self.off.resident(u))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use offload::run::Event;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn standard() -> PreloadCfg {
        crate::config::Config::default().preload
    }

    #[test]
    fn the_standard_config_has_a_valid_preload_with_two_pools() {
        let cfg = standard();
        cfg.validate().unwrap();
        assert!(cfg.units.contains_key("silero") && cfg.units.contains_key("zoey"), "the voices are units");
    }

    /// What the journal keeps of the scheduler's facts: the model by its name, its pool and size, megabytes and
    /// seconds, the signal by its name.
    #[test]
    fn a_fact_of_the_scheduler_is_a_journal_line_with_names() {
        use offload::run::{By, Fact, Why};
        let told = Arc::new(Mutex::new(Vec::new()));
        let t = told.clone();
        let p = Preload::start_told(&standard(), |n| if n == "silero" { 50 << 20 } else { 1 << 20 }, || 0, move |v| t.lock().unwrap().push(v)).unwrap();
        let silero = p.unit("silero").unwrap();
        let line = |f| p.line(f);
        assert_eq!(
            line(Fact::Loaded { unit: silero, took_s: 0.2512, headroom: 3 << 30, by: By::Plan, signal: None }),
            serde_json::json!({"step": "loaded", "loaded": true, "unit": "silero", "silero": true, "pool": "ram", "mb": 50, "took_s": 0.251, "headroom_mb": 3072,
                "by": "plan", "by_plan": true})
        );
        // who asked for the load (a use that waited is a miss) and the signal before it
        let missed = line(Fact::Loaded { unit: silero, took_s: 0.2, headroom: 0, by: By::Use, signal: Some((Signal::SpeechStart as u32, 0.5)) });
        assert_eq!((missed["by"].as_str(), missed["by_use"].as_bool(), missed["signal"].as_str(), missed["after_speech_start_s"].as_f64()),
            (Some("use"), Some(true), Some("speech_start"), Some(0.5)));
        assert_eq!(line(Fact::Loaded { unit: silero, took_s: 0.2, headroom: 0, by: By::Prefetch, signal: None })["by"], "prefetch");
        assert_eq!(
            line(Fact::Unloaded { unit: silero, why: Why::Short, headroom: -(100 << 20) }),
            serde_json::json!({"step": "unloaded", "unloaded": true, "unit": "silero", "silero": true, "pool": "ram", "mb": 50, "why": "short", "why_short": true, "headroom_mb": -100})
        );
        assert_eq!(
            line(Fact::Used { unit: silero, batch: 4, ready: false, wait_s: 0.3, signal: Some((Signal::SentenceSoon as u32, 1.25)) }),
            serde_json::json!({"step": "used", "used": true, "unit": "silero", "silero": true, "pool": "ram", "mb": 50, "ready": false, "wait_s": 0.3, "signal": "sentence_soon", "after_sentence_soon_s": 1.25})
        );
        // a tester shares numbers only: the names stay as the keys of a yes or of a number
        let numbers = crate::journal::kept(crate::journal::Share::Numbers, line(Fact::Unloaded { unit: silero, why: Why::Off, headroom: 0 })).unwrap();
        assert_eq!(numbers, serde_json::json!({"unloaded": true, "silero": true, "mb": 50, "why_off": true, "headroom_mb": 0}));
        assert_eq!(line(Fact::Failed { unit: silero, took_s: 1.0 })["step"], "failed");
        assert_eq!(
            line(Fact::Released { unit: silero, held_s: 0.8204 }),
            serde_json::json!({"step": "released", "released": true, "unit": "silero", "silero": true, "pool": "ram", "mb": 50, "held_s": 0.82})
        );
        // a real use reaches whoever was given to start_told
        p.own("silero", Owner::new(|| Ok(()), || {})).unwrap();
        let uses = p.uses("silero").unwrap();
        drop(uses.notifier.lock().unwrap().wait(uses.unit, 0).unwrap());
        // the load is told on the scheduler's thread, a moment after the use it let go
        let steps = || told.lock().unwrap().iter().map(|v| v["step"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        let t = std::time::Instant::now();
        while steps().len() < 2 && t.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let steps = steps();
        assert!(steps.contains(&"loaded".to_string()) && steps.contains(&"used".to_string()), "{steps:?}");
    }

    #[test]
    fn a_preload_with_a_rent_not_for_two_pools_is_refused() {
        let mut cfg = standard();
        cfg.run.plan.rent_s_per_gib = vec![0.0];
        assert!(cfg.validate().is_err());
    }

    /// 2026-12-13: one way to keep a model in memory whatever the plan, for the voice, the recogniser and the eye
    /// (there were three, and the eye's held nothing). A model kept stays while its memory is short, and leaves once
    /// it is let go.
    #[test]
    fn a_model_kept_stays_while_the_card_is_short_and_leaves_once_let_go() {
        let room = Arc::new(std::sync::atomic::AtomicIsize::new(isize::MAX / 4));
        let r = room.clone();
        let p = Preload::start(&standard(), |_| 1000, move || r.load(Ordering::SeqCst)).unwrap();
        p.own("eye", Owner::new(|| Ok(()), || {})).unwrap();
        let eye = p.uses("eye").unwrap();
        assert_eq!(eye.keep(0), Ok(true));
        assert!(p.resident("eye"));
        room.store(-1, Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(p.resident("eye"), "kept: the plan does not take it");
        eye.release();
        let t = std::time::Instant::now();
        while p.resident("eye") && t.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!p.resident("eye"), "let go with the card short: left");
    }

    /// A use waits for the owner's load; F9 off unloads through the owner; a model not in preload.units has no unit.
    #[test]
    fn a_use_loads_through_its_owner_and_off_unloads_it() {
        let p = Preload::start(&standard(), |_| 1000, || 0).unwrap();
        let loads = Arc::new(AtomicUsize::new(0));
        let (l, u) = (loads.clone(), loads.clone());
        p.own("silero", Owner::new(move || { l.fetch_add(1, Ordering::SeqCst); Ok(()) }, move || { u.fetch_add(100, Ordering::SeqCst); }))
            .unwrap();
        let uses = p.uses("silero").unwrap();
        drop(uses.notifier.lock().unwrap().wait(uses.unit, 0).unwrap());
        assert!(p.resident("silero"));
        uses.notifier.lock().unwrap().notify(Event::Off { unit: uses.unit });
        let t = std::time::Instant::now();
        while p.resident("silero") && t.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(loads.load(Ordering::SeqCst), 101, "one load, one unload");
        assert!(p.uses("no such model").is_none());
        assert!(p.own("no such model", Owner::new(|| Ok(()), || {})).is_err());
    }
}
