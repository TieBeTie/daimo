//! The words of the interface: one file of keys per language (locale/ru.json, locale/en.json), embedded in the
//! program. The code names a key, never a phrase; config.json "locale" picks the language, Russian when it is
//! empty or unknown. `{0}`, `{1}` in a phrase are filled by [`Strings::f`].

use std::collections::HashMap;
use std::sync::OnceLock;

const RU: &str = include_str!("../locale/ru.json");
const EN: &str = include_str!("../locale/en.json");

#[derive(Debug)]
pub struct Strings(HashMap<String, String>);

impl Strings {
    fn parse(json: &str) -> Self {
        Self(serde_json::from_str(json).expect("a locale file is a flat object of strings"))
    }

    /// The phrase of a key; an unknown key shows itself, so a gap is seen at once and never empty.
    pub fn t(&self, key: &str) -> String {
        self.0.get(key).cloned().unwrap_or_else(|| key.to_string())
    }

    /// The phrase of a key when the locale has it: for words that fall back to a name of their own (a tool of an
    /// assistant without a phrase is shown by its name).
    pub fn get(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }

    /// The keys that start with `prefix`, without it, with their phrases (the lines of what is new, by version).
    pub fn with_prefix(&self, prefix: &str) -> Vec<(String, String)> {
        self.0.iter().filter_map(|(k, v)| k.strip_prefix(prefix).map(|rest| (rest.to_string(), v.clone()))).collect()
    }

    /// The phrase of a key with `{0}`, `{1}` … replaced by the arguments.
    pub fn f(&self, key: &str, args: &[&str]) -> String {
        args.iter().enumerate().fold(self.t(key), |s, (i, a)| s.replace(&format!("{{{i}}}"), a))
    }
}

/// The languages of the interface: every phrase has a key in each.
pub const LANGS: [&str; 2] = ["ru", "en"];

/// The words of a language ("ru", "en"); anything else is Russian.
pub fn strings(lang: &str) -> &'static Strings {
    static RUSSIAN: OnceLock<Strings> = OnceLock::new();
    static ENGLISH: OnceLock<Strings> = OnceLock::new();
    match lang {
        "en" => ENGLISH.get_or_init(|| Strings::parse(EN)),
        _ => RUSSIAN.get_or_init(|| Strings::parse(RU)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(s: &Strings) -> Vec<&String> {
        let mut k: Vec<_> = s.0.keys().collect();
        k.sort();
        k
    }

    #[test]
    fn every_language_has_the_same_keys() {
        assert_eq!(keys(strings("ru")), keys(strings("en")), "a phrase missing in one language is a hole in the menu");
    }

    #[test]
    fn a_language_is_picked_by_its_name_and_russian_is_the_fallback() {
        assert_eq!(strings("en").t("menu.quit"), "Quit");
        assert_eq!(strings("ru").t("menu.quit"), "Выход");
        assert_eq!(strings("").t("menu.quit"), "Выход");
        assert_eq!(strings("klingon").t("menu.quit"), "Выход");
    }

    #[test]
    fn an_unknown_key_shows_itself_and_arguments_fill_their_places() {
        assert_eq!(strings("en").t("no.such.key"), "no.such.key");
        assert_eq!((strings("en").get("no.such.key"), strings("en").get("menu.quit").as_deref()), (None, Some("Quit")), "a key asked whether it is there");
        assert_eq!(strings("en").f("api.text_only", &["gemma"]), "gemma · text only");
        assert_eq!(strings("ru").f("menu.mode", &["Ассистент"]), "Режим: Ассистент");
    }

    #[test]
    fn the_spoken_phrases_are_in_both_languages() {
        for key in ["say.opening", "say.no_note", "say.ok", "say.connecting", "say.disconnecting", "say.mode_to", "chat.untitled"] {
            for lang in ["ru", "en"] {
                assert_ne!(strings(lang).t(key), key, "{key} has no {lang} words");
            }
        }
        assert_eq!(strings("en").f("say.connecting", &["mail"]), "Connecting mail.");
    }

    #[test]
    fn the_english_words_have_no_russian_letters() {
        let cyrillic = |c: char| ('\u{0400}'..='\u{04FF}').contains(&c);
        assert!(!strings("en").0.values().any(|v| v.chars().any(cyrillic)));
    }
}
