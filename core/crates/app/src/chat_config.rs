//! The config of a chat (2026-12-01): its tools travel with it, and since 2026-12-14 what its talk is heard and voiced
//! with. A new chat goes on with the config of the chat before (it is the user config as it stands); going back to an
//! older chat brings its own back. The standard config counts only at the first installation. Kept as one small file
//! per chat in the state folder (chat-config/<id>.json). What belongs to the room and the devices (the loudness, the
//! echo of the speakers, the check of my voice, the microphone and the speakers themselves) is no chat's.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// The keys of a chat that are read from the config where they are used: its connectors, browser and profile, Remote
/// Control, what the model may do without asking, the drawing model, Daimo's own tools and whether the eye stays in
/// memory. They come back by the config ([`restored`]).
pub const TOOLS: [&str; 9] =
    ["pack_modes", "browser", "browser_profile", "remote_control", "permission_mode", "draw_model", "daimo_tools", "daimo_tool_off", "eye_keep"];

/// The keys of a chat that the running nets hold: the recogniser, its language and glossary, the cut-in by voice and
/// the end of a phrase, the voice (Zoey is `phonon` with her place `phonon_card`), its rate and the way an answer is
/// voiced, the model of the eye. They come back as a row of the window sets them, one by one ([`talk_sets`]).
pub const TALK: [&str; 12] = [
    "stt", "language", "glossary", "barge_in", "smart_turn", "turn_wait_ms", "tts", "phonon", "phonon_card", "rate_percent", "speech_chunking", "eye",
];

/// The chat's part of a user config.
pub fn snapshot(user: &Value) -> Value {
    Value::Object(TOOLS.iter().chain(&TALK).filter_map(|k| user.get(*k).map(|v| (k.to_string(), v.clone()))).collect::<Map<_, _>>())
}

fn file(state: &Path, chat: &str) -> PathBuf {
    let safe: String = chat.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    state.join("chat-config").join(format!("{safe}.json"))
}

/// Keeps the chat's part of `user` for `chat` (an empty id keeps nothing: no chat yet).
pub fn save(state: &Path, chat: &str, user: &Value) {
    if chat.is_empty() {
        return;
    }
    let path = file(state, chat);
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    let _ = std::fs::write(path, snapshot(user).to_string());
}

/// The part kept for `chat`, None for a chat never left with one (a new chat goes on with the tools as they are).
pub fn load(state: &Path, chat: &str) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(file(state, chat)).ok()?).ok()
}

/// The keys of the tools that come back for a chat with `kept` in its file. A key the file lacks (it was kept before
/// the key became a chat's) stays as it is now: the chat had none of its own.
pub fn restored(kept: &Value) -> Map<String, Value> {
    TOOLS.iter().filter_map(|k| kept.get(*k).map(|v| (k.to_string(), v.clone()))).collect()
}

/// The keys of the talk to set for a chat with `kept` in its file while the config reads `now`: those the chat has
/// other than now, each with its value as a row of the window would send it.
pub fn talk_sets(now: &Value, kept: &Value) -> Vec<(&'static str, String)> {
    let text = |v: &Value| match v {
        Value::String(s) => Some(s.clone()),
        Value::Bool(_) | Value::Number(_) => Some(v.to_string()),
        _ => None,
    };
    TALK.iter().filter_map(|k| kept.get(*k).filter(|v| now.get(*k) != Some(v)).and_then(text).map(|v| (*k, v))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 2026-12-14 (author: «конфиг из общего юзер спейса перенести в локальные чаты, чтобы они унаследовались»): what
    /// a talk is heard and voiced with is the chat's as its tools are. What belongs to the room and the devices (the
    /// loudness, the echo of the speakers, the check of my voice, the microphone) is no chat's: back in an old chat
    /// the sound must not change.
    #[test]
    fn what_a_talk_is_heard_and_voiced_with_is_the_chats_and_the_room_is_not() {
        let user = json!({"stt": "whisper", "language": "en", "glossary": "RoPE", "barge_in": false, "smart_turn": true,
            "turn_wait_ms": 3000, "tts": "baya", "phonon": true, "phonon_card": true, "rate_percent": 40,
            "speech_chunking": "sentences", "eye": "holo-3.1-0.8b",
            "volume_percent": 80, "sound_volume": 0.5, "echo_cancel": true, "speaker_check": false, "phonon_head_db": -38,
            "mic_device": "USB", "speaker_device": "Headphones", "locale": "ru"});
        let kept = snapshot(&user);
        for key in TALK {
            assert_eq!(kept.get(key), user.get(key), "{key} is the chat's");
        }
        for key in ["volume_percent", "sound_volume", "echo_cancel", "speaker_check", "phonon_head_db", "mic_device", "speaker_device", "locale"] {
            assert!(kept.get(key).is_none(), "{key} is the room's");
        }
    }

    /// A chat's key its file lacks (the file was kept before the key became a chat's) stays as it is now: the chat
    /// had none of its own. The standard value would undo my own choice of a voice at each old chat.
    #[test]
    fn a_key_the_chats_file_lacks_stays_as_it_is() {
        assert_eq!(Value::Object(restored(&json!({"browser": "chrome"}))), json!({"browser": "chrome"}));
        assert_eq!(Value::Object(restored(&json!({"eye_keep": true, "tts": "baya", "volume_percent": 10}))), json!({"eye_keep": true}),
            "the keys of the tools come back through the config, the others are set (talk_sets) or are no chat's");
    }

    /// The keys the running nets hold are set again one by one, as a row of the window sets them, and only those the
    /// chat opened has other than now: a recogniser that stays the same is not loaded again.
    #[test]
    fn only_what_the_chat_opened_has_other_than_now_is_set_again() {
        let now = json!({"stt": "parakeet", "tts": "baya", "turn_wait_ms": 500, "barge_in": true, "glossary": "RoPE", "browser": "brave"});
        let kept = json!({"stt": "whisper", "tts": "baya", "turn_wait_ms": 3000, "barge_in": false, "glossary": "", "browser": "chrome"});
        let set = |k: &'static str, v: &str| (k, v.to_string());
        assert_eq!(talk_sets(&now, &kept), vec![set("stt", "whisper"), set("glossary", ""), set("barge_in", "false"), set("turn_wait_ms", "3000")]);
        assert!(talk_sets(&now, &json!({"browser": "chrome"})).is_empty(), "a file of the tools only: nothing of the talk is the chat's own");
        assert!(talk_sets(&kept, &kept).is_empty());
    }

    /// Only the chat's keys are kept, and they come back for that chat; a chat never kept has none, so it goes on with
    /// the tools as they stand, the ones of the chat before.
    #[test]
    fn a_chat_keeps_its_tools_and_a_new_one_goes_on_with_the_last() {
        let d = tempfile::tempdir().unwrap();
        let user = json!({"browser": "chrome", "browser_profile": "Profile 1", "permission_mode": "default",
            "pack_modes": {"gmail": "off"}, "locale": "ru", "volume_percent": 80});
        save(d.path(), "chat-a", &user);
        let kept = load(d.path(), "chat-a").unwrap();
        assert_eq!(kept, json!({"browser": "chrome", "browser_profile": "Profile 1", "permission_mode": "default", "pack_modes": {"gmail": "off"}}));
        assert!(load(d.path(), "chat-b").is_none(), "a new chat: the tools as they are");
        // whether the eye stays in memory is the chat's too
        assert_eq!(snapshot(&json!({"eye_keep": true, "locale": "ru"})), json!({"eye_keep": true}));
        save(d.path(), "", &user);
        assert!(load(d.path(), "").is_none(), "no chat yet, nothing kept");
        save(d.path(), "../x", &user);
        assert!(d.path().join("chat-config").join("___x.json").is_file(), "the id makes a name inside the folder");
    }
}
