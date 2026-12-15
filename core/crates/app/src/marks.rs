//! Where the time between the end of my phrase and the tutor's first sound goes, as common.mark/report_marks:
//! the end of my voice, the text ready, sent to the model, its first text, its first sentence, the first audio of
//! that sentence, the sound begins. Written to the journal as a "latency" event, the Python tutor's format, so the
//! medians of the two cores compare stage by stage.

use std::collections::BTreeMap;
use std::sync::Mutex;

use crate::journal;
use crate::log::say_log;

pub const STAGES: [&str; 7] =
    ["voice_end", "stt_done", "sent", "first_delta", "first_sentence", "tts_ready", "play_start"];

static MARKS: Mutex<BTreeMap<&'static str, f64>> = Mutex::new(BTreeMap::new());
static PENDING: Mutex<BTreeMap<&'static str, f64>> = Mutex::new(BTreeMap::new());

fn stage(name: &str) -> Option<&'static str> {
    STAGES.iter().copied().find(|s| *s == name)
}

/// The first time a stage is reached in this turn counts; later ones do not move it.
pub fn mark(name: &str) {
    mark_at(name, journal::now());
}

pub fn mark_at(name: &str, t: f64) {
    if let Some(s) = stage(name) {
        MARKS.lock().unwrap().entry(s).or_insert(t);
    }
}

/// The listener's marks of a phrase, which belong to the turn that sends it.
pub fn pending(voice_end: f64, stt_done: f64) {
    let mut p = PENDING.lock().unwrap();
    p.insert("voice_end", voice_end);
    p.insert("stt_done", stt_done);
}

/// A message goes to the model: a new turn begins with the marks of its phrase, if it came from the microphone.
pub fn sent() {
    let mut m = MARKS.lock().unwrap();
    m.clear();
    let pending = std::mem::take(&mut *PENDING.lock().unwrap());
    if begins_turn(&pending) {
        journal::turn_begins();
    }
    m.extend(pending);
    m.insert("sent", journal::now());
}

/// Whether a message sent with these marks of the listener begins a turn: a phrase began its own when its speech
/// began (hearing.rs), a typed message has no phrase behind it.
fn begins_turn(pending: &BTreeMap<&'static str, f64>) -> bool {
    !pending.contains_key("voice_end")
}

/// The sound has begun: the stages are written once, and the turn's marks are done.
pub fn report() {
    let m = std::mem::take(&mut *MARKS.lock().unwrap());
    if let Some(f) = fields(&m) {
        say_log("latency", f["detail"].as_str().unwrap_or_default());
        journal::jlog("latency", f);
    }
}

/// The "latency" event: each stage in seconds after the one before, the total, and the line of them all,
/// "stt_done +1.02 | sent +0.03 | ... | total 5.00s"; None without the end of my voice. The stages are numbers so
/// that they stay when the person shares numbers only.
pub fn fields(m: &BTreeMap<&'static str, f64>) -> Option<serde_json::Value> {
    let start = *m.get("voice_end")?;
    let end = *m.get("play_start")?;
    let ms = |s: f64| (s * 1000.0).round() / 1000.0;
    let (mut prev, mut f, mut parts) = (start, serde_json::Map::new(), Vec::new());
    for s in &STAGES[1..] {
        if let Some(&t) = m.get(s) {
            f.insert((*s).into(), ms(t - prev).into());
            parts.push(format!("{s} +{:.2}", t - prev));
            prev = t;
        }
    }
    let total = ((end - start) * 100.0).round() / 100.0;
    f.insert("total".into(), total.into());
    f.insert("detail".into(), format!("{} | total {total:.2}s", parts.join(" | ")).into());
    Some(f.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A typed message begins a turn when it is sent; a phrase began its turn when its speech began.
    #[test]
    fn a_message_with_no_phrase_behind_it_begins_a_turn_when_sent() {
        let mut pending = BTreeMap::new();
        assert!(begins_turn(&pending));
        pending.insert("voice_end", 1.0);
        assert!(!begins_turn(&pending));
    }

    #[test]
    fn the_python_tutors_line() {
        let m: BTreeMap<&'static str, f64> =
            [("voice_end", 10.0), ("stt_done", 11.0), ("sent", 11.02), ("first_delta", 13.5), ("play_start", 15.0)]
                .into_iter()
                .collect();
        let f = fields(&m).unwrap();
        assert_eq!(f["detail"], "stt_done +1.00 | sent +0.02 | first_delta +2.48 | play_start +1.50 | total 5.00s");
        assert_eq!(f["total"], 5.0);
    }

    /// share = numbers dropped the line, and with it every stage: a tester's latency of 8.7 s could not be split
    /// (2026-12, t-c241b31a).
    #[test]
    fn the_stages_are_numbers_that_stay_when_only_numbers_are_shared() {
        let m: BTreeMap<&'static str, f64> =
            [("voice_end", 10.0), ("stt_done", 11.0), ("sent", 11.02), ("first_delta", 13.5), ("play_start", 15.0)]
                .into_iter()
                .collect();
        let kept = journal::kept(journal::Share::Numbers, fields(&m).unwrap()).unwrap();
        assert_eq!(kept, serde_json::json!({"total": 5.0, "stt_done": 1.0, "sent": 0.02, "first_delta": 2.48, "play_start": 1.5}));
        assert!(fields(&BTreeMap::from([("sent", 1.0), ("play_start", 2.0)])).is_none());
    }

    #[test]
    fn a_typed_message_has_no_line() {
        let m: BTreeMap<&'static str, f64> = [("sent", 1.0), ("play_start", 2.0)].into_iter().collect();
        assert!(fields(&m).is_none());
    }
}
