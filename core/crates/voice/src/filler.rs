//! What the tutor says by itself while something takes long: a window opening, the model thinking, a command
//! running. The phrases are in voice/wait_phrases.json, in the language of the interface: for every action its own
//! list, one picked at random, with `{project}` and `{file}` put in.

use std::collections::HashMap;
use std::time::Duration;

use serde::Deserialize;

/// voice/wait_phrases.json: the first phrase after `after_ms` of silence, the next ones every `every_ms`; `phrases`
/// by action: "think", "command", "open_obsidian", "open_cursor", "open_brave".
#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(default)]
pub struct Waiting {
    /// how often the silence is looked at
    pub tick_ms: u64,
    pub after_ms: u64,
    pub every_ms: u64,
    pub phrases: HashMap<String, Vec<String>>,
}

impl Waiting {
    /// The file with the phrases of `locale`, the language of the interface: `"phrases": {"ru": {...}, "en": {...}}`.
    /// A language the file does not have gets no phrases: silence rather than another language.
    pub fn load(path: &std::path::Path, locale: &str) -> Option<Self> {
        let mut file: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
        let phrases = file["phrases"].get_mut(locale).map(serde_json::Value::take).unwrap_or_else(|| serde_json::json!({}));
        file["phrases"] = phrases;
        serde_json::from_value(file).ok()
    }
}

/// The phrases of one wait: when one is due, and which, never the same twice in a row.
#[derive(Debug, Clone)]
pub struct Filler {
    waiting: Waiting,
    action: String,
    vars: Vec<(&'static str, String)>,
    said: usize,
    last: Option<usize>,
}

impl Filler {
    /// `vars`: what the phrases may name, `("project", "wan-dit-lab")`, `("file", "speaker")`.
    pub fn new(waiting: Waiting, action: &str, vars: Vec<(&'static str, String)>) -> Self {
        Self { waiting, action: action.into(), vars, said: 0, last: None }
    }

    /// The phrase due after `quiet` of silence in this wait, if one is: the first after `after_ms`, each next one
    /// `every_ms` later. `seed` is the random choice among the phrases.
    pub fn due(&mut self, quiet: Duration, seed: u64) -> Option<String> {
        let at = if self.said == 0 { self.waiting.after_ms } else { self.waiting.every_ms };
        if quiet < Duration::from_millis(at) {
            return None;
        }
        // a phrase naming something that is not known is left out
        let usable: Vec<usize> = self.list().iter().enumerate()
            .filter(|(_, p)| self.vars_known(p))
            .map(|(i, _)| i)
            .collect();
        if usable.is_empty() {
            return None;
        }
        let mut k = (seed % usable.len() as u64) as usize;
        if usable.len() > 1 && Some(usable[k]) == self.last {
            k = (k + 1) % usable.len();
        }
        let i = usable[k];
        self.said += 1;
        self.last = Some(i);
        let mut phrase = self.list()[i].clone();
        for (name, value) in &self.vars {
            phrase = phrase.replace(&format!("{{{name}}}"), value);
        }
        Some(phrase)
    }

    /// How often to ask [`Filler::due`].
    pub fn tick(&self) -> Duration {
        Duration::from_millis(self.waiting.tick_ms.max(1))
    }

    /// The action this wait is for ("think", "open_cursor").
    pub fn action(&self) -> &str {
        &self.action
    }

    fn list(&self) -> &[String] {
        self.waiting.phrases.get(&self.action).map_or(&[], |v| v.as_slice())
    }

    fn vars_known(&self, phrase: &str) -> bool {
        ["project", "file"].iter().all(|name| {
            !phrase.contains(&format!("{{{name}}}")) || self.vars.iter().any(|(n, v)| n == name && !v.is_empty())
        })
    }
}

/// A random number for [`Filler::due`], from the clock.
pub fn seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() as u64 / 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waiting() -> Waiting {
        let phrases = HashMap::from([
            ("open_cursor".to_string(), vec!["Открываю {file}.".to_string(), "Cursor ещё открывается.".to_string()]),
            ("think".to_string(), vec!["Думаю.".to_string()]),
            ("open_obsidian".to_string(), vec!["Открываю {project}.".to_string()]),
        ]);
        Waiting { tick_ms: 100, after_ms: 3000, every_ms: 5000, phrases }
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    /// The phrases are in the language of the interface (2026-12-04: «Сейчас поищу» was said with English chosen); a
    /// language the file does not have says nothing rather than another language.
    #[test]
    fn the_phrases_are_those_of_the_language_of_the_interface() {
        let path = std::env::temp_dir().join(format!("wait-phrases-{}.json", std::process::id()));
        std::fs::write(&path, r#"{"tick_ms": 200, "after_ms": 1, "every_ms": 2, "phrases": {
            "ru": {"start_search": ["Сейчас поищу."]}, "en": {"start_search": ["Searching now."]}}}"#).unwrap();
        let en = Waiting::load(&path, "en").expect("the file");
        let de = Waiting::load(&path, "de").expect("the file");
        let _ = std::fs::remove_file(&path);
        assert_eq!((en.tick_ms, en.after_ms, en.every_ms), (200, 1, 2));
        assert_eq!(en.phrases["start_search"], ["Searching now."]);
        assert!(de.phrases.is_empty());
    }

    #[test]
    fn nothing_is_said_before_the_first_wait_is_over_then_the_names_are_put_in() {
        let mut f = Filler::new(waiting(), "open_cursor", vec![("file", "speaker".into())]);
        assert_eq!(f.due(secs(2), 0), None);
        assert_eq!(f.due(secs(3), 0).as_deref(), Some("Открываю speaker."));
    }

    #[test]
    fn the_next_phrase_waits_its_own_interval_and_is_never_the_same_twice() {
        let mut f = Filler::new(waiting(), "open_cursor", vec![("file", "speaker".into())]);
        assert!(f.due(secs(3), 0).is_some());
        assert_eq!(f.due(secs(4), 0), None, "the silence after the first phrase counts anew");
        assert_eq!(f.due(secs(5), 0).as_deref(), Some("Cursor ещё открывается."), "not the same phrase again");
    }

    #[test]
    fn every_action_has_its_own_phrases_and_one_phrase_may_repeat() {
        let mut f = Filler::new(waiting(), "think", vec![]);
        assert_eq!(f.due(secs(9), 7).as_deref(), Some("Думаю."));
        assert_eq!(f.due(secs(9), 7).as_deref(), Some("Думаю."));
        assert_eq!(Filler::new(waiting(), "open_brave", vec![]).due(secs(9), 0), None, "an action without phrases is silent");
    }

    #[test]
    fn a_phrase_naming_what_is_not_known_is_left_out() {
        let mut f = Filler::new(waiting(), "open_cursor", vec![]);
        assert_eq!(f.due(secs(3), 0).as_deref(), Some("Cursor ещё открывается."));
        assert_eq!(Filler::new(waiting(), "open_obsidian", vec![]).due(secs(3), 0), None);
    }

    #[test]
    fn the_phrases_are_read_from_json() {
        let w: Waiting = serde_json::from_str(r#"{"after_ms":3000,"every_ms":5000,"phrases":{"think":["Думаю."]}}"#).unwrap();
        assert_eq!(w.phrases["think"], vec!["Думаю.".to_string()]);
    }
}
