//! Short phrases about the tutor itself, handled by Daimo and never sent to the model.
//!
//! No word and no action here (docs/code.md, the author 2026-12-05: a phrase is added without a rebuild). The words
//! are voice/phrases/LANG.json beside config.json, read once per run ([`book`]): a flat object, each key a list of
//! phrases. The phrases of a command NAME are its key `cmd.NAME`, what it does is `voice_commands.NAME` of
//! config.json (a set by a step, a mode, stop…). This file only finds which NAME a phrase is ([`Hear::parse`]): the
//! whole phrase, after any lead words `lead` («давай», «включи», «switch to») and with «please» before or after it.
//! Opening a note and connecting a pack take the rest of the phrase as their argument and keep their own grammar.
//! The other keys hear a yes or a no, a switch, the words of the screen, the buttons of the master, the steps of the
//! old demo. Inside a phrase the words are separated by spaces and any run of spaces matches between them. A word
//! that ends with `*` matches any ending of it («заметк*» is «заметку» and «заметки»). A word that ends with `?` may
//! be absent («я? заканчиваю»). In the keys `demo.*` a `+` joins pieces that all have to be in the phrase. A language
//! other than English hears its own words and the English ones as well.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use regex::Regex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// «открой заметку RoPE»
    Open(String),
    /// «подключи почту», «отключи премьер»: the pack and on or off
    Pack(String, bool),
    /// the command NAME of config.json `voice_commands`, heard by its phrases `cmd.NAME` of voice/phrases: «стоп», «режим тьютора»,
    /// «говори чуть быстрее»
    Said(String),
}

/// The matchers of one language, built from its locale.
pub struct Hear {
    clean: Regex,
    open: Regex,
    pack: Regex,
    /// the commands by name, each its whole phrases, in the order of their names
    said: Vec<(String, Regex)>,
    codex: Regex,
    claude: Regex,
    yes: Regex,
    no: Regex,
    screen: Regex,
    wizard: Regex,
    on: Regex,
    off: Regex,
    demo_hold: Regex,
    /// the steps of the demo from the last to the first, each a list of phrases whose pieces all have to be there
    demo: Vec<(u8, Vec<Vec<Regex>>)>,
}

/// The matchers of a language ("ru", "en"; anything else is Russian), built at its first use and kept.
pub fn hear(lang: &str) -> &'static Hear {
    static RUSSIAN: OnceLock<Hear> = OnceLock::new();
    static ENGLISH: OnceLock<Hear> = OnceLock::new();
    match lang {
        "en" => ENGLISH.get_or_init(|| Hear::new("en")),
        _ => RUSSIAN.get_or_init(|| Hear::new("ru")),
    }
}

/// The words that hear a phrase: those of its own language when it is written in Cyrillic (Russian heard with an English
/// interface too), else those of the interface's language.
pub fn hear_for(text: &str, locale: &str) -> &'static Hear {
    if text.chars().any(|c| ('\u{400}'..='\u{4ff}').contains(&c)) { hear("ru") } else { hear(locale) }
}

/// Where the phrases are: voice/phrases of the program's folder, else of the repository (tests, the author's build).
fn phrase_dir() -> std::path::PathBuf {
    crate::config::voice_dir()
        .map(|voice| voice.join("phrases"))
        .filter(|dir| dir.is_dir())
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/phrases"))
}

/// The phrases of a language ("ru", "en"; anything else is Russian), voice/phrases/LANG.json, read at their first use
/// in this run. A file that is missing or does not parse hears nothing and says why in the log.
pub fn book(lang: &str) -> &'static BTreeMap<String, Vec<String>> {
    static RUSSIAN: OnceLock<BTreeMap<String, Vec<String>>> = OnceLock::new();
    static ENGLISH: OnceLock<BTreeMap<String, Vec<String>>> = OnceLock::new();
    let (cell, lang) = if lang == "en" { (&ENGLISH, "en") } else { (&RUSSIAN, "ru") };
    cell.get_or_init(|| {
        let path = phrase_dir().join(format!("{lang}.json"));
        let read = std::fs::read_to_string(&path).map_err(|e| e.to_string());
        match read.and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string())) {
            Ok(book) => book,
            Err(e) => {
                crate::log::say_log("phrases", &format!("{}: {e}", path.display()));
                BTreeMap::new()
            }
        }
    })
}

/// The names of the commands: the keys `cmd.NAME` of the English phrases, in the order of their names.
pub fn names() -> Vec<String> {
    book("en").keys().filter_map(|key| key.strip_prefix("cmd.")).map(str::to_string).collect()
}

/// The phrases of a key: those of the language, and the English ones too in any other language.
fn phrases(lang: &str, key: &str) -> Vec<String> {
    let langs: &[&str] = if lang == "en" { &["en"] } else { &[lang, "en"] };
    langs.iter().flat_map(|l| book(l).get(key).cloned().unwrap_or_default()).filter(|p| !p.trim().is_empty()).collect()
}

/// One phrase as a pattern: the words in order, `*` any ending, `?` a word that may be absent.
fn pattern(phrase: &str) -> String {
    let words: Vec<&str> = phrase.split_whitespace().collect();
    let mut out = String::new();
    for (i, word) in words.iter().enumerate() {
        let (word, optional) = word.strip_suffix('?').map_or((*word, false), |w| (w, true));
        let p = word.strip_suffix('*').map_or_else(|| regex::escape(word), |stem| format!(r"{}\w*", regex::escape(stem)));
        let last = i + 1 == words.len();
        out += &match (optional, last) {
            (false, true) => p,
            (false, false) => format!(r"{p}\s+"),
            (true, false) => format!(r"(?:{p}\s+)?"),
            (true, true) => format!(r"(?:{p})?"),
        };
    }
    out
}

/// The phrases of a key as one alternative group; a key with no phrase matches nothing.
fn any(lang: &str, key: &str) -> String {
    let all: Vec<String> = phrases(lang, key).iter().map(|p| pattern(p)).collect();
    if all.is_empty() {
        r"[^\s\S]".into()
    } else {
        format!("(?:{})", all.join("|"))
    }
}

fn re(s: &str) -> Regex {
    Regex::new(s).unwrap()
}

impl Hear {
    fn new(l: &str) -> Self {
        let a = |key: &str| any(l, key);
        let me = a("me");
        let demo = (1..=4)
            .rev()
            .map(|step| {
                let all = phrases(l, &format!("demo.{step}"))
                    .iter()
                    .map(|p| p.split('+').map(|piece| re(&format!(r"\b{}\b", pattern(piece)))).collect())
                    .collect();
                (step, all)
            })
            .collect();
        Self {
            clean: re(r"[^\w\s+-]"),
            open: re(&format!(r"^{}\s+(?:{me}\s+)?{}\s+(.+)", a("open"), a("open.what"))),
            pack: re(&format!(r"^(?:({})|({}))\s+(?:{me}\s+)?(.+)", a("pack.on"), a("pack.off"))),
            said: {
                // the lead words and «please» may stand before the phrase, «please» after it
                let lead = format!(r"(?:(?:{}|{})\s+)*", a("lead"), a("please"));
                names().into_iter().map(|name| {
                    let phrase = re(&format!(r"^{lead}{}(?:\s+{})?$", a(&format!("cmd.{name}")), a("please")));
                    (name, phrase)
                }).collect()
            },
            codex: re(&a("codex")),
            claude: re(&a("claude")),
            yes: re(&format!(r"^{}(?:\s|$)", a("yes"))),
            no: re(&format!(r"^{}(?:\s|$)", a("no"))),
            screen: re(&format!(r"(?i)\b{}\b", a("screen"))),
            wizard: re(&format!(r"^{}$", a("wizard"))),
            on: re(&format!(r"^{}$", a("on"))),
            off: re(&format!(r"^{}$", a("off"))),
            demo_hold: re(&format!(r"\b{}", a("demo.hold"))),
            demo,
        }
    }

    /// aliases: what can be said after «подключи» -> the pack.
    pub fn parse(&self, text: &str, aliases: &BTreeMap<String, String>) -> Option<Command> {
        let t = self.clean.replace_all(&text.to_lowercase(), " ").trim().to_string();
        if let Some(m) = self.open.captures(&t) {
            return Some(Command::Open(m[1].trim().to_string()));
        }
        if let Some(m) = self.pack.captures(&t) {
            let rest = &m[3];
            // the longest alias first, so that "google calendar" wins over "google"
            let mut names: Vec<&String> = aliases.keys().collect();
            names.sort_by_key(|a| std::cmp::Reverse(a.chars().count()));
            if let Some(a) = names.into_iter().find(|a| rest.starts_with(a.as_str())) {
                return Some(Command::Pack(aliases[a].clone(), m.get(1).is_some()));
            }
        }
        self.said.iter().find(|(_, phrase)| phrase.is_match(&t)).map(|(name, _)| Command::Said(name.clone()))
    }

    /// The model a phrase names, when Daimo has none and asked which to install: «поставь клод», «кодекс».
    pub fn brain_named(&self, text: &str) -> Option<&'static str> {
        let t = text.to_lowercase();
        if self.codex.is_match(&t) {
            Some("codex")
        } else if self.claude.is_match(&t) {
            Some("claude")
        } else {
            None
        }
    }

    /// A yes or a no to the question the tutor just asked (install, sign in): a short phrase that starts with one, its
    /// punctuation and politeness aside. Anything else is None and goes on as an ordinary phrase.
    pub fn answer(&self, text: &str) -> Option<bool> {
        let t = self.clean.replace_all(&text.to_lowercase(), " ").to_string();
        let words = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if words.is_empty() || words.split(' ').count() > 4 {
            return None;
        }
        if self.no.is_match(&words) {
            Some(false)
        } else if self.yes.is_match(&words) {
            Some(true)
        } else {
            None
        }
    }

    /// Whether the phrase speaks of the screen («здесь», «этот файл»): what is under the pointer goes along (compose.rs).
    pub fn of_screen(&self, text: &str) -> bool {
        self.screen.is_match(text)
    }

    /// Whether a button the model wrote only leads through the master («Пропустить», «Дальше»): the hint has its own.
    pub fn wizard_navigation(&self, label: &str) -> bool {
        self.wizard.is_match(&label.trim().trim_end_matches(['.', '!', '…']).to_lowercase())
    }

    /// A value the model wrote for a switch: Some(true) on, Some(false) off, None neither.
    pub fn switch(&self, value: &str) -> Option<bool> {
        let v = value.trim().to_lowercase();
        match v.as_str() {
            "true" => Some(true),
            "false" => Some(false),
            _ if self.on.is_match(&v) => Some(true),
            _ if self.off.is_match(&v) => Some(false),
            _ => None,
        }
    }

    /// The step of the demo a request asks for, none while the phrase holds it back («wait», «не добавляй»).
    pub fn demo_step(&self, text: &str) -> Option<u8> {
        let t = text.to_lowercase();
        if self.demo_hold.is_match(&t) {
            return None;
        }
        self.demo.iter().find(|(_, all)| all.iter().any(|pieces| pieces.iter().all(|p| p.is_match(&t)))).map(|(step, _)| *step)
    }
}

/// The commands of a phrase in the matchers of the Russian locale (with the English words); see [`Hear::parse`].
#[cfg(test)]
pub fn parse(text: &str, aliases: &BTreeMap<String, String>) -> Option<Command> {
    hear("ru").parse(text, aliases)
}

#[cfg(test)]
fn brain_named(text: &str) -> Option<&'static str> {
    hear("ru").brain_named(text)
}

#[cfg(test)]
fn answer(text: &str) -> Option<bool> {
    hear("ru").answer(text)
}

#[cfg(test)]
mod tests {
    /// The command NAME as the parse finds it.
    fn said(name: &str) -> Option<super::Command> {
        Some(super::Command::Said(name.into()))
    }

    /// The English locale hears the English phrases of every command, and only them; the Russian one hears both.
    #[test]
    fn english_phrases_work_with_the_english_locale() {
        let en = super::hear("en");
        let a: super::BTreeMap<String, String> = [("gmail".to_string(), "gmail".to_string())].into_iter().collect();
        use super::Command::*;
        for (said, want) in [
            ("Stop!", said("stop")),
            ("quiet please", said("stop")),
            ("open note RoPE 3D", Some(Open("rope 3d".into()))),
            ("connect gmail", Some(Pack("gmail".into(), true))),
            ("disable gmail", Some(Pack("gmail".into(), false))),
            ("mode tutor", said("mode_tutor")),
            ("switch to demo mode", said("mode_demo")),
            ("sounds louder", said("sounds_louder")),
            ("speed minus 20", None),
            ("faster", said("faster")),
            ("complaint book", said("complain")),
            ("I'm done for today", said("feedback")),
            ("welcome tour", said("welcome")),
            ("стоп", None),
            ("режим тьютора", None),
        ] {
            assert_eq!(en.parse(said, &a), want, "{said}");
        }
        assert_eq!(en.answer("yes, sure"), Some(true));
        assert_eq!(en.answer("not now"), Some(false));
        assert_eq!(en.answer("да"), None, "a Russian yes is not English");
        assert_eq!(en.brain_named("install Codex"), Some("codex"));
        assert_eq!(en.brain_named("клод"), None);
        assert_eq!(super::hear("ru").parse("stop", &a), said("stop"), "Russian hears the English words too");
        assert_eq!(super::hear("ru").parse("стоп", &a), said("stop"));
    }

    /// The words of the screen, the buttons of the master and the switches of `[[set]]` come from the locale too.
    #[test]
    fn the_other_matchers_follow_the_locale() {
        let (ru, en) = (super::hear("ru"), super::hear("en"));
        assert!(ru.of_screen("вот это выдели") && ru.of_screen("this line") && en.of_screen("this line"));
        assert!(!en.of_screen("вот это выдели") && !ru.of_screen("что-то совсем другое"));
        assert!(ru.wizard_navigation("Пропустить.") && ru.wizard_navigation("Skip") && en.wizard_navigation("Next"));
        assert!(!en.wizard_navigation("Пропустить") && !ru.wizard_navigation("Открыть Obsidian"));
        assert_eq!((ru.switch("вкл"), ru.switch("выкл"), ru.switch("on"), ru.switch("TRUE")), (Some(true), Some(false), Some(true), Some(true)));
        assert_eq!((en.switch("вкл"), en.switch("off"), en.switch("maybe")), (None, Some(false), None));
        assert_eq!((ru.demo_step("Где это в коде?"), ru.demo_step("подожди"), en.demo_step("What does a spark do?")), (Some(3), None, Some(1)));
    }

    /// Every word a command is heard by lives in the locales: the code of the matchers names no word of a language.
    #[test]
    fn the_matchers_name_no_word_of_a_language() {
        let cyrillic = |c: char| ('\u{0400}'..='\u{04FF}').contains(&c);
        for (file, text) in [
            ("commands.rs", include_str!("commands.rs")),
            ("compose.rs", include_str!("compose.rs")),
            ("ui.rs", include_str!("ui.rs")),
            ("main.rs", include_str!("main.rs")),
        ] {
            let code = text.split("#[cfg(test)]").next().unwrap();
            for (n, line) in code.lines().enumerate() {
                let line = line.split("//").next().unwrap();
                assert!(!line.chars().any(cyrillic), "{file}:{}: {line}", n + 1);
            }
        }
    }

    #[test]
    fn the_model_to_install_is_heard_by_its_name() {
        assert_eq!(super::brain_named("Поставь Кодекс."), Some("codex"));
        assert_eq!(super::brain_named("давай клод"), Some("claude"));
        assert_eq!(super::brain_named("Claude Code"), Some("claude"));
        assert_eq!(super::brain_named("что ты умеешь?"), None);
    }

    #[test]
    fn a_yes_or_a_no_is_heard_through_punctuation_and_politeness() {
        for said in ["Да", "да.", "Да, давай!", "давай", "ага", "конечно", "угу", "Хорошо", "ок", "Yes", "yeah, sure", "okay", "go ahead", "Да, установи"] {
            assert_eq!(super::answer(said), Some(true), "{said}");
        }
        for said in ["Нет", "нет, спасибо", "не надо", "Не нужно.", "потом", "позже", "No", "nope", "not now", "no, thanks"] {
            assert_eq!(super::answer(said), Some(false), "{said}");
        }
        for said in ["а что такое Codex?", "да ну, расскажи лучше про RoPE и его частоты", "нетривиальный вопрос", ""] {
            assert_eq!(super::answer(said), None, "{said}: not an answer, the phrase goes on as usual");
        }
    }

    #[test]
    fn the_end_of_work_and_a_request_for_feedback_start_the_interview() {
        let a = Default::default();
        for phrase in ["Я заканчиваю", "на сегодня всё", "На сегодня все.", "оставить отзыв", "хочу оставить отзыв", "I'm done for today", "leave feedback"] {
            assert_eq!(super::parse(phrase, &a), said("feedback"), "{phrase}");
        }
        assert_eq!(super::parse("я заканчиваю функцию attention", &a), None, "work on code is not the end of work");
        assert_eq!(super::parse("хватит", &a), said("stop"), "хватит stays the stop of the voice");
    }

    #[test]
    fn the_tour_begins_by_its_name_and_not_inside_a_sentence() {
        let a = Default::default();
        for phrase in ["Мастер", "включи мастера", "режим мастера", "Знакомство", "начнём знакомство", "welcome tour", "setup guide"] {
            assert_eq!(super::parse(phrase, &a), said("welcome"), "{phrase}");
        }
        assert_eq!(super::parse("расскажи про знакомство с Obsidian", &a), None);
        assert_eq!(super::parse("расскажи про мастер-класс по attention", &a), None);
    }

    /// The demo (2026-12-05, the author): «speak a little faster» is Daimo's own command, a set of config.json
    /// `voice_commands`, heard by several phrases of each language; a number said («скорость плюс 20») goes to the model.
    #[test]
    fn a_phrase_about_the_speed_is_a_command_of_the_config() {
        let a = BTreeMap::new();
        for locale in ["ru", "en"] {
            for said in ["Говори чуть быстрее.", "говори быстрее", "Побыстрее, пожалуйста.", "faster", "Speak a little faster.", "speed up please"] {
                assert_eq!(hear_for(said, locale).parse(said, &a), Some(Command::Said("faster".into())), "{locale}: {said}");
            }
            for said in ["говори медленнее", "slow down", "speak a bit slower"] {
                assert_eq!(hear_for(said, locale).parse(said, &a), Some(Command::Said("slower".into())), "{locale}: {said}");
            }
            assert_eq!(hear_for("скорость плюс 20", locale).parse("скорость плюс 20", &a), None);
        }
    }

    /// The phrases are voice/phrases/LANG.json, edited without a rebuild (2026-12-05): both languages have every key
    /// the matchers read, and each command NAME of the English phrases has its Russian ones.
    #[test]
    fn both_phrase_files_have_every_key_the_matchers_read() {
        let mut keys: Vec<String> = ["open", "open.what", "me", "pack.on", "pack.off", "lead", "please", "codex", "claude", "yes", "no", "screen", "wizard", "on", "off", "demo.hold", "demo.1", "demo.2", "demo.3", "demo.4"]
            .iter().map(|k| k.to_string()).collect();
        keys.extend(names().into_iter().map(|name| format!("cmd.{name}")));
        for lang in ["ru", "en"] {
            for key in &keys {
                assert!(book(lang).get(key).is_some_and(|p| !p.is_empty()), "voice/phrases/{lang}.json has no {key}");
            }
        }
        assert!(!names().is_empty());
    }

    /// The words of the phrase's own language are heard whatever the interface's language (the demo of 2026-12-02: an
    /// English interface did not hear a Russian command).
    #[test]
    fn a_russian_command_is_heard_with_an_english_interface() {
        let a = BTreeMap::new();
        assert_eq!(hear_for("стоп", "en").parse("стоп", &a), said("stop"));
    }

    /// The demo (2026-12-03): «поставь папку заметок C:/Users/ramaf/Documents/Daimo Demo» and «А где я не вижу
    /// отображения…» were taken for steps of the old RoPE demo, and its prepared English explanation opened rope.py in
    /// Cursor in the middle of demo 3. A phrase of demo 3 is no step of the old demo.
    #[test]
    fn a_phrase_of_demo_three_is_no_step_of_the_old_demo() {
        for said in ["поставь папку заметок C:/Users/ramaf/Documents/Daimo Demo", "А где я не вижу отображения с бывающего?", "Почему?", "Перенеси эту таблицу в Google Таблицу."] {
            assert_eq!(hear("en").demo_step(said), None, "en: {said}");
            assert_eq!(hear("ru").demo_step(said), None, "ru: {said}");
        }
    }

    #[test]
    fn socrates_is_the_tutor_mode_by_voice() {
        let a = Default::default();
        assert_eq!(super::parse("режим сократа", &a), said("mode_tutor"));
        assert_eq!(super::parse("включи сократа", &a), said("mode_tutor"));
    }

    #[test]
    fn switches_to_the_coder_in_russian_and_english() {
        let a = Default::default();
        assert_eq!(super::parse("режим кодера", &a), said("mode_coder"));
        assert_eq!(super::parse("включи режим кодера", &a), said("mode_coder"));
        assert_eq!(super::parse("switch to coder mode", &a), said("mode_coder"));
        // English names the mode before the word «mode», as the interface in English is spoken (2026-12-04)
        assert_eq!(super::parse("tutor mode", &a), said("mode_tutor"));
        assert_eq!(super::parse("switch to assistant mode", &a), said("mode_assistant"));
        assert_eq!(super::parse("режим демо", &a), said("mode_demo"), "the demo is still the demo");
    }

    #[test]
    fn switches_to_demo_in_russian_and_english() {
        let a = Default::default();
        assert_eq!(super::parse("режим демо", &a), said("mode_demo"));
        assert_eq!(super::parse("switch to demo mode", &a), said("mode_demo"));
    }
    use super::*;

    fn aliases() -> BTreeMap<String, String> {
        [("почт", "gmail"), ("gmail", "gmail"), ("google calendar", "calendar"), ("calendar", "calendar")]
            .into_iter()
            .map(|(a, k)| (a.to_string(), k.to_string()))
            .collect()
    }

    #[test]
    fn the_commands() {
        let a = aliases();
        assert_eq!(parse("Стоп!", &a), said("stop"));
        assert_eq!(parse("замолчи пожалуйста", &a), said("stop"));
        assert_eq!(parse("Открой заметку RoPE 3D", &a), Some(Command::Open("rope 3d".into())));
        assert_eq!(parse("Подключи почту.", &a), Some(Command::Pack("gmail".into(), true)));
        assert_eq!(parse("отключи google calendar", &a), Some(Command::Pack("calendar".into(), false)));
        assert_eq!(parse("Режим тьютора", &a), said("mode_tutor"));
        assert_eq!(parse("давай включим режим режиссёра", &a), said("mode_director"));
        assert_eq!(parse("скорость минус 20", &a), None);
        assert_eq!(parse("говори быстрее", &a), said("faster"));
        assert_eq!(parse("звуки тише", &a), said("sounds_quieter"));
        assert_eq!(parse("открой книгу жалоб", &a), said("complain"));
    }

    #[test]
    fn questions_and_long_phrases_go_to_the_model() {
        let a = aliases();
        assert_eq!(parse("ты сейчас в режиме тьютора или нет?", &a), None);
        assert_eq!(parse("почему стоп-градиент здесь нужен и как он работает", &a), None);
        assert_eq!(parse("Это нормализация.", &a), None);
    }
}
