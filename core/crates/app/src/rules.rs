//! What an action tells the model, how urgently, and whether it shows its card: one table, `voice/actions.json`
//! beside config.json, read once per run. A rule is the default, then the kind of the action over it, then where it
//! came from over that (the person's hand, the voice, the model, a step played by its hint button). Every place that
//! answers the model or shows a card asks `rule(kind, by)` instead of deciding for itself (docs/actions.md).

use serde::Deserialize;
use std::collections::BTreeMap;

/// What of an action's result goes back to the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToModel {
    Never,
    NextUser,
    Errors,
    Always,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub to_model: ToModel,
    /// an error goes at once and cuts the model's turn (a goto that failed is like a phrase left unanswered)
    pub now: bool,
    pub card: bool,
    /// the model waits for the result before it goes on (its tools); everything else runs behind it
    pub wait: bool,
}

impl Rule {
    /// This result, ok or failed, goes to the model.
    /// This result went well and waits for her next phrase, in its header (to_model next_user).
    pub fn carries(&self, ok: bool) -> bool {
        ok && self.to_model == ToModel::NextUser
    }

    pub fn sends(&self, ok: bool) -> bool {
        match self.to_model {
            ToModel::Always => true,
            ToModel::Errors | ToModel::NextUser => !ok,
            ToModel::Never => false,
        }
    }
}

/// One layer of the table: only the fields it names change the rule under it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    to_model: Option<ToModel>,
    now: Option<bool>,
    card: Option<bool>,
    wait: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Table {
    #[serde(default)]
    default: Layer,
    #[serde(default)]
    kinds: BTreeMap<String, Layer>,
    #[serde(default)]
    by: BTreeMap<String, Layer>,
}

/// With no table at all: errors go back after the turn, cards show, nothing waits.
const BASE: Rule = Rule { to_model: ToModel::Errors, now: false, card: true, wait: false };

impl Table {
    pub fn parse(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| e.to_string())
    }

    pub fn rule(&self, kind: &str, by: &str) -> Rule {
        let mut r = BASE;
        for layer in [Some(&self.default), self.kinds.get(kind), self.by.get(by)].into_iter().flatten() {
            r.to_model = layer.to_model.unwrap_or(r.to_model);
            r.now = layer.now.unwrap_or(r.now);
            r.card = layer.card.unwrap_or(r.card);
            r.wait = layer.wait.unwrap_or(r.wait);
        }
        r
    }

    pub fn kinds(&self) -> impl Iterator<Item = &String> {
        self.kinds.keys()
    }

    pub fn sources(&self) -> impl Iterator<Item = &String> {
        self.by.keys()
    }
}

fn file() -> std::path::PathBuf {
    crate::config::voice_dir()
        .map(|voice| voice.join("actions.json"))
        .filter(|f| f.is_file())
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/actions.json"))
}

/// The table of this run: voice/actions.json, read at its first use. One that is missing or does not parse keeps
/// the base rule and says why in the log.
pub fn table() -> &'static Table {
    static TABLE: std::sync::OnceLock<Table> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let path = file();
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| Table::parse(&t)) {
            Ok(t) => t,
            Err(why) => {
                crate::log::say_log("rules", &format!("{}: {why}; the base rule holds", path.display()));
                Table::default()
            }
        }
    })
}

/// The rule of an action of KIND that came from BY.
pub fn rule(kind: &str, by: &str) -> Rule {
    table().rule(kind, by)
}

/// Where an action came from.
pub const HAND: &str = "hand";
pub const VOICE: &str = "voice";
pub const MODEL: &str = "model";
pub const PLAYED_STEP: &str = "played_step";
/// a chat opened brings its own settings back (chat_config): nobody asked for each of them
pub const CHAT: &str = "chat";

#[cfg(test)]
mod tests {
    use super::*;

    /// The layers: default, then the kind, then the source, each changing only what it names.
    #[test]
    fn a_rule_is_the_default_then_its_kind_then_its_source() {
        let t = Table::parse(r#"{"default":{"card":true},"kinds":{"tool":{"to_model":"always","wait":true}},"by":{"played_step":{"to_model":"errors"}}}"#).unwrap();
        assert_eq!(t.rule("tool", "model"), Rule { to_model: ToModel::Always, now: false, card: true, wait: true });
        assert_eq!(t.rule("tool", "played_step").to_model, ToModel::Errors, "the source over the kind");
        assert!(t.rule("tool", "played_step").wait, "what the source does not name stays the kind's");
        assert_eq!(t.rule("unknown", "nobody"), BASE);
        assert!(Table::parse(r#"{"kinds":{"set":{"crad":false}}}"#).is_err(), "a misspelt field is an error, not a silent default");
    }

    /// The demo (2026-12-05, her words at 15:04): moving the speed slider showed a card «the speed changed», the
    /// change she had just made with her own hand. A setting changed by hand shows no card; by voice or by the model
    /// it does, since nothing else on the screen says it happened.
    #[test]
    fn a_setting_moved_by_hand_shows_no_card() {
        assert!(!rule("set", HAND).card, "her hand on the slider");
        assert!(rule("set", VOICE).card && rule("set", MODEL).card);
        assert_eq!(rule("set", MODEL).to_model, ToModel::Errors, "a set that went well is no news to the model");
    }

    /// Her words of 2026-12-05 (17:45): what she changes herself, by hand or by voice, waits in one queue and goes
    /// with her next phrase. The demo's «starting value» unknown to the model came from a slider it never heard of.
    #[test]
    fn what_she_changes_herself_goes_with_her_next_phrase() {
        assert_eq!(rule("set", HAND).to_model, ToModel::NextUser, "her hand on the slider");
        assert_eq!(rule("set", VOICE).to_model, ToModel::NextUser, "her voice command");
    }

    /// What goes back to the model (her table of 2026-12-05): the model's own tools always, it waits for them; a step
    /// played by its button only its failures; a plugin or a connector always, the model must know what it now has;
    /// a failed goto at once, like a phrase of the person left unanswered.
    #[test]
    fn the_shipped_table_answers_the_model_as_she_decided() {
        let tool = rule("tool", MODEL);
        assert!(tool.sends(true) && tool.sends(false) && tool.wait);
        assert_eq!(rule("set", VOICE).to_model, ToModel::NextUser);
        assert!(!rule("set", VOICE).sends(true));
        assert!(!rule("remember", MODEL).sends(true) && rule("remember", MODEL).sends(false));
        let played = rule("tool", PLAYED_STEP);
        assert!(!played.sends(true) && played.sends(false));
        assert!(rule("plugin", MODEL).sends(true) && rule("connector", MODEL).sends(true));
        assert_eq!(rule("plugin", HAND).to_model, ToModel::NextUser, "a plugin she installs waits in the same queue");
        let action = rule("action", MODEL);
        assert!(action.sends(false) && !action.sends(true) && action.now);
        assert!(!rule("set", VOICE).now && !rule("set", VOICE).wait, "nothing else waits or cuts in");
    }

    /// The demo (core.log 16:30:08, 2026-12-06): the model's own edit answered it «changed» in a message of its own,
    /// the model began a turn on it, and her «Yes» a second later waited 3.5 s for that turn to be cut. An edit that
    /// went well goes with her next phrase instead, in its header; a failed one still goes at once.
    #[test]
    fn a_model_edit_that_went_well_waits_for_her_next_phrase() {
        let edit = rule("edit", MODEL);
        assert!(edit.carries(true) && !edit.sends(true), "no message of its own");
        assert!(edit.sends(false) && !edit.carries(false), "a failure at once");
        assert!(!edit.wait, "the model does not wait for it");
        assert!(!rule("edit", PLAYED_STEP).carries(true), "a played step's edit is no news at all");
        assert!(rule("tool", MODEL).sends(true), "reading and running still answer the model");
    }

    /// Every kind and source the code asks for is in the shipped table, and the table names no other.
    #[test]
    fn the_shipped_table_names_what_the_code_asks_for() {
        let kinds: Vec<&str> = table().kinds().map(String::as_str).collect();
        assert_eq!(kinds, ["action", "connector", "edit", "plugin", "remember", "set", "tool"]);
        let by: Vec<&str> = table().sources().map(String::as_str).collect();
        assert_eq!(by, [CHAT, HAND, MODEL, PLAYED_STEP, VOICE]);
    }

    /// 2026-12-14: a chat opened brings its own settings back (chat_config). Nobody asked for each of them: no card
    /// shows, and the model hears nothing, not even of one that could not be set.
    #[test]
    fn what_a_chat_brings_back_shows_no_card_and_tells_the_model_nothing() {
        let r = rule("set", CHAT);
        assert!(!r.card && !r.sends(true) && !r.sends(false) && !r.carries(true), "{r:?}");
    }
}
