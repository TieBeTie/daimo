//! Numbers of the talk read back from the journal (voice/sessions/<date>.jsonl), with no marking by hand: they
//! compare two settings or two algorithms on the same talks or on the same replayed recordings.
//!
//! Cutting in over the tutor: a cut-in is better when it comes sooner after my voice begins and is not more often
//! false. A cut-in is false when what follows it is not a phrase of mine: the tutor's own echo, a phrase too quiet
//! to send, or nothing heard before the next cut-in.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct Barge {
    /// cut-ins taken (a "cut_in" event each)
    pub cut_ins: usize,
    /// the median time from the start of my voice to the cut-in, s (None: no cut-in)
    pub median_s: Option<f64>,
    /// the share of cut-ins followed by echo, a quiet phrase or nothing, 0 to 1 (None: no cut-in)
    pub false_share: Option<f64>,
}

/// The cut-in numbers of a journal, its events in order.
pub fn barge(events: &[Value]) -> Barge {
    let kind = |e: &Value| e["kind"].as_str().unwrap_or_default().to_string();
    let mut after: Vec<f64> = Vec::new();
    let mut false_ones = 0;
    for (i, e) in events.iter().enumerate().filter(|(_, e)| kind(e) == "cut_in") {
        if let Some(s) = e["after_voice_s"].as_f64() {
            after.push(s);
        }
        // what came of it: the first phrase event after it, before the next cut-in
        let outcome = events[i + 1..].iter().map(kind).find(|k| matches!(k.as_str(), "heard" | "echo" | "quiet" | "cut_in"));
        if outcome.as_deref() != Some("heard") {
            false_ones += 1;
        }
    }
    let cut_ins = events.iter().filter(|e| kind(e) == "cut_in").count();
    Barge {
        cut_ins,
        median_s: median(&mut after),
        false_share: (cut_ins > 0).then(|| false_ones as f64 / cut_ins as f64),
    }
}

/// The end of my phrase: better when it is decided sooner after my last word and is not more often too early. An end
/// was too early when the rest of the sentence came a moment later and was joined to it ("joined").
#[derive(Debug, Clone, PartialEq)]
pub struct Ends {
    /// phrases ended and sent (an "end" event each)
    pub ends: usize,
    /// the median time from my last word to the end, s
    pub median_s: Option<f64>,
    /// the share of ends whose tail was joined to them, 0 to 1
    pub early_share: Option<f64>,
}

pub fn ends(events: &[Value]) -> Ends {
    let kind = |e: &Value| e["kind"].as_str().unwrap_or_default().to_string();
    let mut after: Vec<f64> = events.iter().filter(|e| kind(e) == "end").filter_map(|e| e["after_voice_s"].as_f64()).collect();
    let n = events.iter().filter(|e| kind(e) == "end").count();
    let joined = events.iter().filter(|e| kind(e) == "joined").count();
    Ends { ends: n, median_s: median(&mut after), early_share: (n > 0).then(|| joined as f64 / n as f64) }
}

fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 })
}

/// The events of a journal file; lines that are not JSON are skipped.
pub fn read(path: &std::path::Path) -> std::io::Result<Vec<Value>> {
    Ok(std::fs::read_to_string(path)?.lines().filter_map(|l| serde_json::from_str(l).ok()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_cut_in_is_timed_from_my_voice_and_false_unless_a_phrase_of_mine_follows() {
        let events = vec![
            json!({"kind": "cut_in", "after_voice_s": 0.3}),
            json!({"kind": "heard", "text": "стоп"}),
            json!({"kind": "cut_in", "after_voice_s": 0.9}),
            json!({"kind": "echo", "text": "the tutor's own words"}),
            json!({"kind": "cut_in", "after_voice_s": 0.5}),
            json!({"kind": "latency", "total": 1.2}),
            json!({"kind": "quiet"}),
            json!({"kind": "cut_in", "after_voice_s": 0.4}),
        ];
        let b = barge(&events);
        assert_eq!(b.cut_ins, 4);
        assert_eq!(b.median_s, Some(0.45), "0.3, 0.4, 0.5, 0.9");
        assert_eq!(b.false_share, Some(0.75), "echo, quiet and nothing after the last one: three of four");
    }

    #[test]
    fn the_end_of_a_phrase_is_timed_from_my_last_word_and_early_when_its_tail_follows() {
        let events = vec![
            json!({"kind": "end", "after_voice_s": 0.6}),
            json!({"kind": "heard", "text": "открой заметку"}),
            json!({"kind": "end", "after_voice_s": 0.5}),
            json!({"kind": "joined"}),
            json!({"kind": "end", "after_voice_s": 0.9}),
        ];
        let e = ends(&events);
        assert_eq!(e.ends, 3);
        assert_eq!(e.median_s, Some(0.6));
        assert_eq!(e.early_share, Some(1.0 / 3.0), "one end was too early: its tail came and was joined to it");
    }

    #[test]
    fn a_talk_without_cut_ins_has_no_numbers_to_compare() {
        let b = barge(&[json!({"kind": "heard", "text": "привет"})]);
        assert_eq!(b, Barge { cut_ins: 0, median_s: None, false_share: None });
    }

    #[test]
    fn the_journal_is_read_line_by_line_past_a_broken_line() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("j.jsonl");
        std::fs::write(&p, "{\"kind\": \"cut_in\", \"after_voice_s\": 0.2}\nnot json\n{\"kind\": \"heard\"}\n").unwrap();
        assert_eq!(barge(&read(&p).unwrap()).false_share, Some(0.0));
    }
}
