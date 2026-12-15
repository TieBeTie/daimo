//! The components of the settings that the model may change: the sections of the window «Параметры»
//! (`menu::SECTIONS`), each with its keys of config.json. One schema for three uses (docs/code.md): the prompt names
//! only the components, one line each ([`prompt_lines`]); `[[set: COMPONENT]]` returns the keys of one with their
//! values now and what may be set ([`describe`]); `[[set: KEY = VALUE]]` is checked against it before it is done
//! ([`check`]). The values and the choices come from the same `MenuView` the window draws its rows from.

use crate::menu::MenuView;

/// The components in the order of the window, what each is about for the model, and their keys.
pub const COMPONENTS: [(&str, &str, &[&str]); 6] = [
    ("assistant", "who answers and how", &["mode", "model"]),
    ("ear", "speech recognition", &["stt", "language", "echo_cancel", "speaker_check", "barge_in", "smart_turn", "turn_wait_ms", "glossary"]),
    ("mouth", "the voice that reads the answers", &["tts", "volume_percent", "rate_percent", "sound_volume", "speech_chunking", "phonon_head_db"]),
    ("eye", "the model that finds where to click on the screen", &["eye"]),
    ("interface", "the words of the interface and the updates", &["locale", "silent_update"]),
    ("feedback", "what goes to the author", &["share", "complaint_book", "complaint_every_s"]),
];

/// What a key accepts.
#[derive(Debug, Clone, PartialEq)]
pub enum Allowed {
    /// one of a few values fixed in the program
    OneOf(Vec<String>),
    /// one of a list that grows with the computer or the config: the models, the modes, the devices, the chats
    List(Vec<String>),
    Range(i32, i32),
    Switch,
    Text(&'static str),
}

/// A key of a component: its value now (None: not shown) and what it accepts.
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub key: &'static str,
    pub now: Option<String>,
    pub allowed: Allowed,
}

fn one_of(list: &[&str]) -> Allowed {
    Allowed::OneOf(list.iter().map(|s| s.to_string()).collect())
}

/// The keys of a component with what the window shows now; None for a name that is no component.
pub fn keys(component: &str, v: &MenuView) -> Option<Vec<Key>> {
    let (_, _, names) = COMPONENTS.iter().find(|(id, _, _)| *id == component)?;
    Some(names.iter().map(|name| key(name, v)).collect())
}

fn key(name: &'static str, v: &MenuView) -> Key {
    let (now, allowed) = match name {
        "mode" => (Some(v.mode.clone()), Allowed::List(v.modes.iter().map(|(id, _)| id.clone()).collect())),
        "model" => {
            let (now, mut ids) = match v.brain.as_str() {
                "codex" => (v.codex_model.clone(), v.choices.codex_models.iter().map(|c| c.id.clone()).collect::<Vec<_>>()),
                "api" => (v.api_model.clone(), v.api_models.iter().map(|m| m.id.clone()).collect()),
                _ => (v.model.clone(), v.choices.models.iter().map(|c| c.id.clone()).collect()),
            };
            ids.push("back".into());
            (Some(now), Allowed::List(ids))
        }
        "stt" => (Some(v.stt.clone()), Allowed::OneOf(v.models.ear.iter().map(|m| m.id.clone()).collect())),
        "language" => (Some(v.language.clone()), Allowed::List(v.choices.languages.clone())),
        "eye" => (Some(v.eye.clone()), Allowed::List(v.models.eye.iter().map(|m| m.id.clone()).collect())),
        "echo_cancel" => (Some(v.echo_on.to_string()), Allowed::Switch),
        "barge_in" => (Some(v.barge_in.to_string()), Allowed::Switch),
        "smart_turn" => (Some(v.smart_turn.to_string()), Allowed::Switch),
        "turn_wait_ms" => (Some(v.turn_wait_ms.to_string()), Allowed::Range(v.turn_wait_range_ms.0, v.turn_wait_range_ms.1)),
        "silent_update" => (Some(v.silent_update.to_string()), Allowed::Switch),
        "speaker_check" => (Some(v.speaker_on.to_string()), Allowed::Switch),
        "glossary" => (None, Allowed::Text("comma-separated terms for Whisper, from the next phrase")),
        "tts" => {
            let now = if v.tts.is_empty() { "microsoft".to_string() } else { v.tts.clone() };
            (Some(now), Allowed::OneOf(v.models.voices().into_iter().map(|voice| voice.id).collect()))
        }
        "volume_percent" => (Some(v.volume.to_string()), Allowed::Range(v.volume_range.0, v.volume_range.1)),
        "rate_percent" => (Some(v.rate.to_string()), Allowed::Range(v.rate_range.0, v.rate_range.1)),
        "sound_volume" => (Some(v.sounds.to_string()), Allowed::Range(v.sounds_range.0, v.sounds_range.1)),
        "speech_chunking" => (Some(v.chunking.clone()), one_of(&["first_then_rest", "sentences"])),
        // dB below full scale: from the step of 16-bit PCM (−90 dB) up to full scale
        "phonon_head_db" => (Some(v.phonon_head_db.to_string()), Allowed::Range(-(20.0 * f32::from(i16::MAX).log10()).round() as i32, 0)),
        "locale" => (Some(v.locale.clone()), one_of(&["ru", "en"])),
        "share" => (Some(v.share.clone()), one_of(&["text", "numbers", "off"])),
        "complaint_book" => (Some(v.complaint_book.to_string()), Allowed::Switch),
        "complaint_every_s" => (Some(v.complaint_every_s.to_string()), Allowed::Range(crate::menu::COMPLAINT_EVERY.0, crate::menu::COMPLAINT_EVERY.1)),
        other => unreachable!("{other} is in COMPONENTS without a way to read it"),
    };
    Key { key: name, now, allowed }
}

/// Whether a chat opened may bring this value back (chat_config): what the schema allows now, and a key outside the
/// schema. A glossary with no terms is a glossary too: the model clears none, a chat that had none brings none.
pub fn fits_chat(key: &str, value: &str, v: &MenuView) -> bool {
    (key == "glossary" && value.is_empty()) || !matches!(check(key, value, v), Some(Err(_)))
}

/// A key of the schema by its name, with its value now and what it accepts; None for a name outside the schema.
pub fn find(name: &str, v: &MenuView) -> Option<Key> {
    COMPONENTS.iter().find_map(|(_, _, names)| names.iter().find(|n| **n == name)).map(|n| key(n, v))
}

/// The control the window «Параметры» draws for a value that accepts `allowed`: a switch for on and off, segments for
/// up to `segments_max` fixed choices, a list that drops down for more and for a list that grows, a slider for a
/// range, a field for words. One rule for the rows of the schema and the rows outside it.
pub fn control(allowed: &Allowed, segments_max: usize) -> trayui::model::Control {
    use trayui::model::Control;
    match allowed {
        Allowed::Switch => Control::Switch,
        Allowed::Range(..) => Control::Slider,
        Allowed::Text(_) => Control::Field,
        Allowed::OneOf(list) if list.len() <= segments_max => Control::Segments,
        Allowed::OneOf(_) | Allowed::List(_) => Control::Dropdown,
    }
}

/// The lines of the prompt: the components only, one line each with the names of their keys.
pub fn prompt_lines() -> String {
    let mut out = String::from(
        "Settings by component: [[set: COMPONENT]] returns its keys, their values now and the allowed values (the models \
         you may switch to are in assistant); then [[set: KEY = VALUE]] changes one.",
    );
    for (id, what, names) in COMPONENTS {
        out += &format!("\n- {id} ({what}): {}", names.join(", "));
    }
    out
}

/// What `[[set: COMPONENT]]` returns to the model: the keys of the component, their values now and what may be set.
/// A key alone names its component. None for a name that is neither.
pub fn describe(name: &str, v: &MenuView) -> Option<String> {
    let component = COMPONENTS.iter().find(|(id, _, names)| *id == name || names.contains(&name))?;
    let (id, what, _) = component;
    let mut out = format!("[Settings of {id} ({what}). Change one with [[set: KEY = VALUE]].");
    for k in keys(id, v)? {
        let allowed = match &k.allowed {
            Allowed::OneOf(list) | Allowed::List(list) => format!("one of {}", list.join(", ")),
            Allowed::Range(least, most) => format!("an integer from {least} to {most}"),
            Allowed::Switch => "true or false".into(),
            Allowed::Text(how) => (*how).into(),
        };
        out += &match &k.now {
            Some(now) => format!("\n- {} = {now}; {allowed}", k.key),
            None => format!("\n- {}: {allowed}", k.key),
        };
    }
    Some(out + "]")
}

/// Every component described, as the prompt carried it before the components were asked for (the measurement in
/// talk.rs compares the two).
pub fn describe_all(v: &MenuView) -> String {
    COMPONENTS.iter().filter_map(|(id, _, _)| describe(id, v)).collect::<Vec<_>>().join("\n")
}

/// The check of `[[set: KEY = VALUE]]` against the schema: None for a key it does not hold (the core decides as
/// before), else whether the value is allowed and why not.
pub fn check(key: &str, value: &str, v: &MenuView) -> Option<Result<(), String>> {
    let (id, _, _) = COMPONENTS.iter().find(|(_, _, names)| names.contains(&key))?;
    let k = keys(id, v)?.into_iter().find(|k| k.key == key)?;
    let ok = match &k.allowed {
        Allowed::OneOf(list) | Allowed::List(list) => list.iter().any(|x| x == value),
        Allowed::Range(least, most) => value.trim_start_matches('+').trim_end_matches('%').parse::<i32>().is_ok_and(|n| (*least..=*most).contains(&n)),
        Allowed::Switch => crate::commands::hear(&v.locale).switch(value).is_some(),
        Allowed::Text(_) => !value.trim().is_empty(),
    };
    Some(if ok { Ok(()) } else { Err(format!("{key} = {value} is not allowed: {}", describe(key, v).unwrap_or_default())) })
}

/// Keys outside the components whose value is one of a fixed list: facts of the computer kept in the user config.
pub const FACTS: [(&str, &[&str]); 1] = [("browser", &crate::browser::NAMES)];

/// The value of `[[set: KEY = VALUE]]` for a key outside the components, in the kind of its value in the config
/// `standard`: a group (an object) is never set whole, the refusal names its sub-keys, a number is a number, a word
/// stays a word, a switch is on or off in the words of `locale`, a list is a JSON list. A key without a kind (none,
/// null) takes the text as a JSON value or as itself, as before.
pub fn value_for(key: &str, text: &str, standard: &serde_json::Value, locale: &str) -> Result<serde_json::Value, String> {
    use serde_json::Value;
    let refuse = |kind: &str| Err(format!("{key} = {text} is not allowed: {key} is {kind}"));
    if let Some((_, list)) = FACTS.iter().find(|(k, _)| *k == key) {
        return if list.contains(&text.trim()) { Ok(Value::String(text.trim().into())) } else { refuse(&format!("one of {}", list.join(", "))) };
    }
    match standard.get(key) {
        Some(Value::Object(group)) => Err(format!("{key} = {text} is not allowed: {key} is a group of settings, not one value. Its keys: {}",
            group.keys().map(String::as_str).collect::<Vec<_>>().join(", "))),
        Some(Value::Bool(_)) => crate::commands::hear(locale).switch(text).map(Value::Bool).map_or_else(|| refuse("on or off"), Ok),
        Some(Value::Number(_)) => match crate::config::parse_value(text) {
            n @ Value::Number(_) => Ok(n),
            _ => refuse("a number"),
        },
        Some(Value::String(_)) => Ok(Value::String(text.to_string())),
        Some(Value::Array(_)) => match crate::config::parse_value(text) {
            list @ Value::Array(_) => Ok(list),
            _ => refuse("a JSON list"),
        },
        Some(Value::Null) | None => Ok(crate::config::parse_value(text)),
    }
}

/// The `[[set: KEY = VALUE]]` a command of the interface means: the hotkeys of the speed (a step of `rate_step` within
/// its range), the sliders and the voicing of the menu, a row of the window. Every change goes the way of `[[set]]`
/// and shows its card (ui::show_setting); None for a command that changes no setting.
/// A setting of a range moved by `by` from its value now, within its range: a voice command of config.json
/// `voice_commands` and the menu's «быстрее» alike. None for a key that is no range of the schema.
pub fn step(key: &str, by: i32, v: &MenuView) -> Option<(&'static str, String)> {
    let k = find(key, v)?;
    let Allowed::Range(least, most) = k.allowed else { return None };
    let now: i32 = k.now?.parse().ok()?;
    Some((k.key, (now + by).clamp(least, most).to_string()))
}

pub fn as_set(command: &crate::ui::Command, v: &MenuView, rate_step: i32) -> Option<(&'static str, String)> {
    use crate::ui::Command;
    match command {
        Command::Faster => step("rate_percent", rate_step, v),
        Command::Slower => step("rate_percent", -rate_step, v),
        Command::Rate(p) => Some(("rate_percent", p.to_string())),
        Command::Volume(p) => Some(("volume_percent", p.to_string())),
        Command::SoundVolume(p) => Some(("sound_volume", p.to_string())),
        Command::Chunking(way) => Some(("speech_chunking", way.to_string())),
        Command::EditSetting(key, value) => Some((key, value.clone())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> MenuView {
        MenuView {
            brain: "claude".into(),
            model: "claude-sonnet-5-5".into(),
            mode: "assistant".into(),
            modes: vec![("tutor".into(), "Сократ".into()), ("assistant".into(), "Ассистент".into())],
            choices: crate::config::Choices {
                models: ["claude-sonnet-5-5", "claude-opus-5-5"].iter().map(|&id| crate::config::Choice::from(id)).collect(),
                ..Default::default()
            },
            stt: "parakeet".into(),
            models: crate::local_models::standard(),
            tts: "eugene".into(),
            volume: 40,
            volume_range: (0, 200),
            rate: 50,
            rate_range: (-50, 100),
            chunking: "sentences".into(),
            locale: "ru".into(),
            ..Default::default()
        }
    }

    /// The model may set the language of recognition, to one of the languages of the config only.
    #[test]
    fn the_language_of_recognition_is_set_from_the_list_of_the_config() {
        let mut v = MenuView { language: "auto".into(), ..view() };
        v.choices.languages = vec!["auto".into(), "ru".into(), "en".into()];
        assert_eq!(find("language", &v).unwrap().now.as_deref(), Some("auto"));
        assert_eq!(check("language", "en", &v), Some(Ok(())));
        assert!(matches!(check("language", "klingon", &v), Some(Err(_))));
    }

    /// A chat opened brings back only what this computer can take now: a recogniser removed since stays away, and
    /// nothing is said of it to the model, which asked for nothing (main.rs, TalkEvent::Set by rules::CHAT).
    #[test]
    fn a_chat_brings_back_only_what_the_schema_allows_now() {
        let v = MenuView { models: crate::local_models::standard(), ..view() };
        assert!(fits_chat("stt", "parakeet", &v) && !fits_chat("stt", "gone-model", &v));
        assert!(fits_chat("turn_wait_ms", &v.turn_wait_ms.to_string(), &v) && !fits_chat("turn_wait_ms", "-5", &v));
        assert!(fits_chat("glossary", "", &v) && fits_chat("glossary", "RoPE", &v), "no terms is a glossary too");
        assert!(fits_chat("phonon", "true", &v) && fits_chat("phonon_card", "false", &v), "outside the schema: the handler decides");
    }

    /// The components are the sections the person sees: one decomposition for the person and for the model. Since
    /// 2026-12-14 a component may have its rows in two places, the chat's own in the main window and the room's in
    /// «Параметры»; the eye has only the chat's.
    #[test]
    fn the_components_are_the_sections_of_the_window() {
        let ids: Vec<&str> = COMPONENTS.iter().map(|(id, _, _)| *id).collect();
        let (window, chat) = (crate::menu::SECTIONS, crate::menu::CHAT_SECTIONS);
        assert!(ids.iter().all(|id| window.contains(id) || chat.contains(id)), "{ids:?}");
        assert!(window.iter().chain(&chat).all(|id| ids.contains(id)), "{ids:?}");
        assert_eq!(ids.iter().filter(|id| !window.contains(id)).collect::<Vec<_>>(), [&"eye"]);
        for (id, _, _) in COMPONENTS {
            assert!(keys(id, &view()).is_some_and(|k| !k.is_empty()), "{id} has its keys");
        }
    }

    /// The book of complaints is on for everyone and how often it writes is a setting (2026-12-01: the testers' builds
    /// had no book, it ran only in the debugging build): a switch and a range of seconds in «Отзыв», 30 s standard.
    #[test]
    fn the_complaint_book_is_a_switch_and_its_interval_a_range_of_seconds() {
        let v = MenuView { complaint_book: true, complaint_every_s: 30, ..view() };
        let feedback = keys("feedback", &v).unwrap();
        let book = feedback.iter().find(|k| k.key == "complaint_book").expect("the switch of the book");
        assert_eq!((book.now.as_deref(), &book.allowed), (Some("true"), &Allowed::Switch));
        let every = feedback.iter().find(|k| k.key == "complaint_every_s").expect("its interval");
        assert_eq!(every.now.as_deref(), Some("30"));
        assert!(matches!(every.allowed, Allowed::Range(lo, hi) if lo <= 30 && hi >= 600));
        let standard: serde_json::Value = serde_json::from_str(crate::config::STANDARD).unwrap();
        assert_eq!((standard["complaint_book"].as_bool(), standard["complaint_every_s"].as_f64()), (Some(true), Some(30.0)));
    }

    /// The threshold of the head of Zoey's sentences is a key of «Голос» (2026-12-04: the person raises it by voice):
    /// dB below full scale, from the step of 16-bit PCM up to full scale.
    #[test]
    fn the_head_threshold_of_zoey_is_a_key_of_the_mouth_in_db() {
        let v = MenuView { phonon_head_db: -38, ..view() };
        let head = keys("mouth", &v).unwrap().into_iter().find(|k| k.key == "phonon_head_db").expect("the head threshold");
        assert_eq!((head.now.as_deref(), &head.allowed), (Some("-38"), &Allowed::Range(-90, 0)));
        assert_eq!(check("phonon_head_db", "-30", &v), Some(Ok(())));
        assert!(matches!(check("phonon_head_db", "-120", &v), Some(Err(_))));
        assert!(matches!(check("phonon_head_db", "6", &v), Some(Err(_))));
        let standard: serde_json::Value = serde_json::from_str(crate::config::STANDARD).unwrap();
        assert_eq!(standard["phonon_head_db"].as_i64(), Some(-38));
    }

    /// The eye is chosen by voice too (2026-12-12): one of the models of the catalog's `eye`.
    #[test]
    fn the_eye_is_one_of_the_models_of_its_table() {
        let v = MenuView { eye: "holo-3.1-0.8b".into(), ..view() };
        let eye = keys("eye", &v).unwrap().into_iter().next().unwrap();
        assert_eq!((eye.key, eye.now.as_deref()), ("eye", Some("holo-3.1-0.8b")));
        assert_eq!(check("eye", "holo-3.1-0.8b", &v), Some(Ok(())));
        assert!(matches!(check("eye", "whisper", &v), Some(Err(_))));
    }

    /// Cutting Daimo in by voice is a switch of «Ухо» (2026-12-01): off, only a tap of the left Ctrl cuts it in.
    #[test]
    fn cutting_in_by_voice_is_a_switch_of_the_ear() {
        let v = MenuView { barge_in: false, ..view() };
        let ear = keys("ear", &v).unwrap();
        let barge = ear.iter().find(|k| k.key == "barge_in").expect("the switch of the cut-in");
        assert_eq!((barge.now.as_deref(), &barge.allowed), (Some("false"), &Allowed::Switch));
    }

    /// The prompt names the components and their keys, one line each, and no value or model of them.
    #[test]
    fn the_prompt_names_only_the_components() {
        let lines = prompt_lines();
        assert_eq!(lines.lines().count(), 1 + COMPONENTS.len(), "{lines}");
        assert!(lines.contains("- mouth (the voice that reads the answers): tts, volume_percent, rate_percent, sound_volume, speech_chunking, phonon_head_db"));
        assert!(!lines.contains("claude-opus") && !lines.contains("eugene"), "values come on request: {lines}");
    }

    /// `[[set: assistant]]` returns its keys, the values now and the allowed ones: the models it may switch to.
    #[test]
    fn a_component_tells_its_keys_values_and_allowed_values() {
        let a = describe("assistant", &view()).unwrap();
        assert!(a.contains("- model = claude-sonnet-5-5; one of claude-sonnet-5-5, claude-opus-5-5, back"), "{a}");
        assert!(a.contains("- mode = assistant; one of tutor, assistant"), "{a}");
        let m = describe("mouth", &view()).unwrap();
        assert!(m.contains("- volume_percent = 40; an integer from 0 to 200") && m.contains("- tts = eugene; one of microsoft,"), "{m}");
        assert_eq!(describe("volume_percent", &view()), Some(m), "a key names its component");
        assert_eq!(describe("nothing", &view()), None);
    }

    /// The control of the window is the schema's kind of value: one rule for every row, so the window and `[[set]]`
    /// cannot drift apart.
    #[test]
    fn the_control_of_a_setting_is_the_kind_of_its_value() {
        use trayui::model::Control;
        let two = Allowed::OneOf(vec!["ru".into(), "en".into()]);
        assert_eq!(control(&Allowed::Switch, 3), Control::Switch);
        assert_eq!(control(&Allowed::Range(0, 200), 3), Control::Slider);
        assert_eq!(control(&Allowed::Text("words"), 3), Control::Field);
        assert_eq!(control(&two, 3), Control::Segments);
        assert_eq!(control(&two, 1), Control::Dropdown, "more fixed choices than segments: a list");
        assert_eq!(control(&Allowed::List(vec!["a".into()]), 3), Control::Dropdown, "a list that grows with the computer or the config drops down");
        assert!(matches!(find("model", &view()), Some(Key { allowed: Allowed::List(_), .. })), "the models come from the config");
        assert!(matches!(find("locale", &view()), Some(Key { allowed: Allowed::OneOf(_), .. })));
        assert_eq!(find("no_such_key", &view()), None);
    }

    /// A model or a voice written into config.json `models` is a choice at once: no list of them in the code.
    #[test]
    fn the_choices_of_the_ear_and_the_mouth_are_the_table_of_models() {
        let mut v = view();
        assert!(matches!(check("tts", "anna", &v), Some(Err(_))));
        v.models.mouth[1].voices.push("anna".into());
        v.models.ear[0].id = "vosk".into();
        assert_eq!(check("tts", "anna", &v), Some(Ok(())));
        assert_eq!(check("stt", "vosk", &v), Some(Ok(())));
        assert_eq!(check("tts", "microsoft", &v), Some(Ok(())));
    }

    /// The check of a value is the same schema: a value outside it is refused with what is allowed.
    #[test]
    fn the_check_of_a_setting_is_the_schema() {
        let v = view();
        assert_eq!(check("stt", "whisper", &v), Some(Ok(())));
        assert!(matches!(check("stt", "vosk", &v), Some(Err(why)) if why.contains("one of parakeet, whisper")));
        assert!(matches!(check("volume_percent", "500", &v), Some(Err(_))));
        assert_eq!(check("rate_percent", "+20", &v), Some(Ok(())));
        assert_eq!(check("echo_cancel", "вкл", &v), Some(Ok(())));
        assert!(matches!(check("model", "gpt-6", &v), Some(Err(_))));
        assert_eq!(check("model", "back", &v), Some(Ok(())));
        assert_eq!(check("plugin", "cursor", &v), None, "a key outside the schema is decided by the core as before");
    }

    /// A tester's model wrote `[[set: memory = on]]`: the group of the memory limits became a word, the config stopped
    /// parsing and Daimo quit at every start. A key outside the components takes the kind of its standard value: a
    /// group is refused with its sub-keys, a number must be a number, a word stays a word, a switch is on or off.
    #[test]
    fn a_value_takes_the_kind_of_its_standard_value_and_a_group_is_never_a_word() {
        let standard = serde_json::json!({"memory": {"index_lines": 200, "rule_bytes": 4000}, "logs_every_s": 600,
            "glossary": "RMSNorm", "record_input": false, "gpu_owners": ["wan.exe"], "invite": null});
        let set = |key: &str, text: &str| value_for(key, text, &standard, "ru");
        let refused = set("memory", "on").unwrap_err();
        assert!(refused.contains("memory") && refused.contains("index_lines") && refused.contains("rule_bytes"), "{refused}");
        assert!(set("memory", r#"{"index_lines": 100}"#).is_err(), "a group is changed key by key, not replaced");
        assert_eq!(set("logs_every_s", "900"), Ok(serde_json::json!(900)));
        assert!(set("logs_every_s", "often").is_err());
        assert_eq!(set("glossary", "70"), Ok(serde_json::json!("70")), "a word stays a word");
        assert_eq!(set("record_input", "вкл"), Ok(serde_json::json!(true)));
        assert!(set("record_input", "maybe").is_err());
        assert_eq!(set("gpu_owners", r#"["a.exe"]"#), Ok(serde_json::json!(["a.exe"])));
        assert!(set("gpu_owners", "a.exe").is_err());
        assert_eq!(set("invite", "abc"), Ok(serde_json::json!("abc")), "no kind to keep: the text as before");
    }

    /// The author (2026-12-05): every change of a setting goes one way and shows its card. F7 and F8, the sliders of
    /// the menu, its voicing choice, the voice's «звуки громче» and a row of the window were each applied apart, with
    /// no card; each is now the `[[set]]` of its key, whose card always shows. Other commands are none.
    #[test]
    fn a_step_moves_a_range_within_its_ends() {
        let v = MenuView { rate: 50, rate_range: (-25, 60), sounds: 95, sounds_range: (0, 100), ..Default::default() };
        assert_eq!(super::step("rate_percent", 20, &v), Some(("rate_percent", "60".into())), "up to the end of the range");
        assert_eq!(super::step("rate_percent", -20, &v), Some(("rate_percent", "30".into())));
        assert_eq!(super::step("sound_volume", 10, &v), Some(("sound_volume", "100".into())));
        assert_eq!(super::step("locale", 1, &v), None, "a choice of words has no step");
    }

    /// Every voice command of the standard config has its phrases in both locales and each phrase key its action;
    /// a set names a range of the schema, a mode one of the modes.
    #[test]
    fn every_voice_command_has_its_phrases_and_its_action() {
        let cfg = crate::config::Config::default();
        for lang in trayui::locale::LANGS {
            let heard: Vec<String> = crate::commands::book(lang).keys().filter_map(|k| k.strip_prefix("cmd.")).map(str::to_string).collect();
            assert_eq!(heard, cfg.voice_commands.keys().cloned().collect::<Vec<_>>(), "{lang}");
        }
        let v = MenuView::default();
        // a voice command names a mode of the program or one of the author's folder (voice/modes)
        let voice = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
        let modes = crate::modes::Modes::load(&voice.join("prompts"), &[voice.join("modes")]).unwrap();
        for (name, action) in &cfg.voice_commands {
            match action {
                crate::config::VoiceAction::Set { set, by } => assert!(super::step(set, *by, &v).is_some(), "{name}: {set} is no range"),
                crate::config::VoiceAction::Mode { mode } => assert!(modes.get(mode).is_some(), "{name}: {mode}"),
                crate::config::VoiceAction::Do { .. } => {}
            }
        }
    }

    /// The demo (2026-12-05, core.log 19:11:46): «Speak little faster» was Daimo's own command, the speed changed
    /// and the model never heard the phrase, though its scenario writes the code on it: the take stopped after
    /// «Opening both.». In the modes of config `voice_commands_to_model` a set by voice also goes to the model.
    /// Her rule, kept in the demo too (2026-12-06): what she changes herself goes with her next phrase as [set: …];
    /// no mode sends a spoken set to the model at once. The demo no longer waits for «Speak a little faster»: its
    /// writing starts in the same turn as «Saved.».
    #[test]
    fn a_spoken_set_goes_with_the_next_phrase_in_every_mode() {
        let cfg = crate::config::Config::default();
        for mode in ["demo", "tutor", "assistant"] {
            assert!(!cfg.voice_command_to_model("faster", mode), "{mode}");
        }
        assert!(!cfg.voice_command_to_model("stop", "demo"), "stop is never a phrase for the model");
    }

    #[test]
    fn every_command_that_changes_a_setting_is_a_set_of_its_key() {
        use crate::ui::Command;
        let v = view(); // rate +50, in -50 … 100
        let set = |c: Command| as_set(&c, &v, 10);
        assert_eq!(set(Command::Faster), Some(("rate_percent", "60".into())));
        assert_eq!(set(Command::Slower), Some(("rate_percent", "40".into())));
        assert_eq!(as_set(&Command::Faster, &MenuView { rate: 100, ..view() }, 10), Some(("rate_percent", "100".into())), "within its range");
        assert_eq!(set(Command::Rate(-20)), Some(("rate_percent", "-20".into())));
        assert_eq!(set(Command::Volume(150)), Some(("volume_percent", "150".into())));
        assert_eq!(set(Command::SoundVolume(40)), Some(("sound_volume", "40".into())));
        assert_eq!(set(Command::Chunking("first_then_rest")), Some(("speech_chunking", "first_then_rest".into())));
        assert_eq!(set(Command::EditSetting("echo_cancel", "false".into())), Some(("echo_cancel", "false".into())));
        assert_eq!(set(Command::Toggle), None);
    }

    /// The browser is a fact of the computer in the user config: `[[set: browser = chrome]]` names one Daimo knows.
    #[test]
    fn the_browser_is_one_daimo_knows() {
        let standard = serde_json::json!({"browser": ""});
        assert_eq!(value_for("browser", "chrome", &standard, "ru"), Ok(serde_json::json!("chrome")));
        let refused = value_for("browser", "netscape", &standard, "ru").unwrap_err();
        assert!(refused.contains("brave, chrome, edge, vivaldi, opera, yandex, firefox"), "{refused}");
        assert_eq!(value_for("browser", "yandex", &standard, "ru"), Ok(serde_json::json!("yandex")));
    }
}
