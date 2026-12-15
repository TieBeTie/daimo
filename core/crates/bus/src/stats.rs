//! The statistics sink: every number of a metric record becomes a sample of the series `kind.field`, its last
//! `window` values kept for the median and the quantiles. The journal's records are not measurements.

use std::collections::{BTreeMap, VecDeque};

use serde_json::Value;

use crate::{Group, Record, Sink};

/// One measurement over time: how many, and its last values.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Series {
    pub count: u64,
    last: VecDeque<f64>,
}

impl Series {
    /// The q-quantile (0 to 1) of the values kept, by the nearest rank. None before the first value.
    pub fn quantile(&self, q: f64) -> Option<f64> {
        if self.last.is_empty() {
            return None;
        }
        let mut v: Vec<f64> = self.last.iter().copied().collect();
        v.sort_by(f64::total_cmp);
        // nearest rank: the smallest value with at least q of the values at or below it
        let rank = (q.clamp(0.0, 1.0) * v.len() as f64).ceil() as usize;
        Some(v[rank.saturating_sub(1)])
    }

    fn push(&mut self, x: f64, window: usize) {
        self.count += 1;
        if self.last.len() == window {
            self.last.pop_front();
        }
        self.last.push_back(x);
    }

    pub fn median(&self) -> Option<f64> {
        self.quantile(0.5)
    }
}

/// The series of every metric, by `kind.field`.
#[derive(Debug, Clone)]
pub struct Stats {
    window: usize,
    pub series: BTreeMap<String, Series>,
}

impl Stats {
    pub fn new(window: usize) -> Self {
        Stats { window, series: BTreeMap::new() }
    }

    pub fn add(&mut self, r: &Record) {
        if r.group == Group::Journal {
            return;
        }
        let mut found = Vec::new();
        numbers(&r.fields, r.kind, &mut found);
        for (name, x) in found {
            self.series.entry(name).or_default().push(x, self.window);
        }
    }
}

/// The numbers of an object and of the objects in it, each named by its path from `prefix`.
fn numbers(v: &Value, prefix: &str, out: &mut Vec<(String, f64)>) {
    if let Value::Object(o) = v {
        for (k, v) in o {
            let path = format!("{prefix}.{k}");
            match v {
                Value::Number(n) => out.extend(n.as_f64().map(|x| (path, x))),
                Value::Object(_) => numbers(v, &path, out),
                _ => {}
            }
        }
    }
}

impl Sink for std::sync::Arc<std::sync::Mutex<Stats>> {
    fn take(&mut self, batch: &[Record]) {
        let mut s = self.lock().unwrap();
        batch.iter().for_each(|r| s.add(r));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rec(group: Group, kind: &'static str, fields: Value) -> Record {
        Record { group, kind, t: 0.0, fields }
    }

    #[test]
    fn each_number_of_a_metric_is_a_series_of_its_own() {
        let mut s = Stats::new(8);
        s.add(&rec(Group::Turn, "latency", json!({"stt_done": 0.2, "total": 1.5, "detail": "text is no number"})));
        s.add(&rec(Group::Turn, "latency", json!({"stt_done": 0.4, "total": 2.5})));
        assert_eq!(s.series.keys().collect::<Vec<_>>(), vec!["latency.stt_done", "latency.total"]);
        assert_eq!(s.series["latency.total"].count, 2);
    }

    #[test]
    fn nested_numbers_are_named_by_their_path() {
        let mut s = Stats::new(8);
        s.add(&rec(Group::Hearing, "stt_load", json!({"start_ms": 1500, "warm": {"ms": 900}, "warmed": true})));
        assert!(s.series.contains_key("stt_load.warm.ms"));
        assert!(!s.series.contains_key("stt_load.warmed"), "a yes-no answer is no measurement");
    }

    #[test]
    fn the_journal_is_not_measured() {
        let mut s = Stats::new(8);
        s.add(&rec(Group::Journal, "heard", json!({"dur": 1.2})));
        assert!(s.series.is_empty());
    }

    #[test]
    fn median_and_quantiles_over_the_last_window_only() {
        let mut s = Stats::new(4);
        for v in [100.0, 1.0, 2.0, 3.0, 4.0] {
            s.add(&rec(Group::Turn, "x", json!({"v": v})));
        }
        let x = &s.series["x.v"];
        assert_eq!(x.count, 5, "every value is counted");
        assert_eq!(x.median(), Some(2.0), "100 fell out of the window of 4: 1 2 3 4, nearest rank");
        assert_eq!(x.quantile(1.0), Some(4.0));
        assert_eq!(x.quantile(0.0), Some(1.0));
        assert_eq!(Series::default().median(), None);
    }
}
