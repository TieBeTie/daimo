//! The config tree `metrics` of voice/config.json, checked strictly: an unknown key, a missing key or a value out of
//! its range is an error that names the key.

use serde::Deserialize;
use serde_json::Value;

/// Where the consumer thread runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Core {
    /// the last logical processor, the one the hot threads are least likely to take
    Last,
    /// wherever Windows puts it
    Any,
    /// this logical processor
    Index(usize),
}

/// The groups of metrics, one switch each. The journal is not among them: it follows `share`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Groups {
    pub turn: bool,
    pub hearing: bool,
    pub sound: bool,
    pub memory: bool,
    pub handoff: bool,
    pub voice_likeness: bool,
}

/// config.json `metrics`: `on` all the groups at once; `core` of the consumer thread ("last", "any" or an index);
/// `queue` records a ring of one thread holds before it drops; `flush_ms` between two drains; `window` the last
/// values of a measurement its median and quantiles are taken over.
#[derive(Debug, Clone, PartialEq)]
pub struct MetricsCfg {
    pub on: bool,
    pub core: Core,
    pub queue: usize,
    pub flush_ms: u64,
    pub window: usize,
    pub groups: Groups,
}

impl MetricsCfg {
    pub fn parse(v: &Value) -> Result<Self, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            on: bool,
            core: Value,
            queue: usize,
            flush_ms: u64,
            window: usize,
            groups: Groups,
        }
        let r: Raw = serde_json::from_value(v.clone()).map_err(|e| format!("metrics: {e}"))?;
        let core = match &r.core {
            Value::String(s) if s == "last" => Core::Last,
            Value::String(s) if s == "any" => Core::Any,
            Value::Number(n) if n.as_u64().is_some() => Core::Index(n.as_u64().unwrap_or_default() as usize),
            other => return Err(format!("metrics.core: \"last\", \"any\" or the index of a processor, not {other}")),
        };
        for (key, value) in [("queue", r.queue as u64), ("flush_ms", r.flush_ms), ("window", r.window as u64)] {
            if value == 0 {
                return Err(format!("metrics.{key}: must be above 0"));
            }
        }
        Ok(MetricsCfg { on: r.on, core, queue: r.queue, flush_ms: r.flush_ms, window: r.window, groups: r.groups })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn full() -> Value {
        json!({"on": true, "core": "last", "queue": 4096, "flush_ms": 250, "window": 256,
               "groups": {"turn": true, "hearing": true, "sound": false, "memory": false, "handoff": false, "voice_likeness": false}})
    }

    #[test]
    fn the_whole_tree_is_read() {
        let c = MetricsCfg::parse(&full()).unwrap();
        assert_eq!((c.on, c.core, c.queue, c.flush_ms, c.window), (true, Core::Last, 4096, 250, 256));
        assert!(c.groups.turn && c.groups.hearing && !c.groups.sound);
    }

    #[test]
    fn the_core_is_last_any_or_an_index() {
        for (v, want) in [(json!("last"), Core::Last), (json!("any"), Core::Any), (json!(5), Core::Index(5))] {
            let mut j = full();
            j["core"] = v;
            assert_eq!(MetricsCfg::parse(&j).unwrap().core, want);
        }
        let mut j = full();
        j["core"] = json!("first");
        assert!(MetricsCfg::parse(&j).unwrap_err().contains("metrics.core"));
    }

    #[test]
    fn an_unknown_key_is_an_error_that_names_it() {
        let mut j = full();
        j["flush"] = json!(1);
        assert!(MetricsCfg::parse(&j).unwrap_err().contains("flush"));
        let mut j = full();
        j["groups"]["latency"] = json!(true);
        assert!(MetricsCfg::parse(&j).unwrap_err().contains("latency"));
    }

    #[test]
    fn a_missing_key_is_an_error_not_a_default() {
        let mut j = full();
        j.as_object_mut().unwrap().remove("window");
        assert!(MetricsCfg::parse(&j).unwrap_err().contains("window"));
        let mut j = full();
        j["groups"].as_object_mut().unwrap().remove("sound");
        assert!(MetricsCfg::parse(&j).unwrap_err().contains("sound"));
    }

    #[test]
    fn sizes_and_periods_of_zero_are_refused() {
        for key in ["queue", "flush_ms", "window"] {
            let mut j = full();
            j[key] = json!(0);
            assert!(MetricsCfg::parse(&j).unwrap_err().contains(key), "{key} = 0");
        }
    }
}
