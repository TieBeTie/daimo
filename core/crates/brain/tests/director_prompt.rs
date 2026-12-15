//! The director's prompt itself (voice/modes/director/prompt.txt): short enough that its middle is not skipped, and
//! holding the rules taken from Wan 2.2's prompt rewriter (system_prompt.py, T2V_A14B_EN_SYS_PROMPT) and the
//! interactive director.

use std::fs;
use std::path::Path;

fn director() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/modes/director/prompt.txt");
    fs::read_to_string(path).unwrap()
}

#[test]
fn the_director_prompt_is_at_most_650_words() {
    let words = director().split_whitespace().count();
    assert!(words <= 650, "{words} words");
}

#[test]
fn the_director_prompt_holds_the_rules_of_wans_rewriter() {
    let text = director();
    for rule in ["day time", "never add a subject", "style first", "fills most of the frame"] {
        assert!(text.to_lowercase().contains(rule), "no rule {rule:?}");
    }
}

#[test]
fn the_director_keeps_a_scene_card_and_offers_the_next_steps() {
    let text = director().to_lowercase();
    for rule in ["scene card", "offer two or three", "every 4 seconds"] {
        assert!(text.contains(rule), "no rule {rule:?}");
    }
}

/// 22.11 23:53–23:56 the director refused three times to send «a house in a winter forest»: it waited, as this prompt
/// told it, for "chunk 1:" in wan-dit-lab's live.log. The Live of wan.exe listens on its port before its first chunk
/// and writes no such line, so the line never came and nothing was sent (docs/2026-11-23-director-live-readiness.md).
#[test]
fn the_director_sends_while_live_listens_and_waits_for_no_line_of_its_log() {
    let text = director();
    assert!(!text.contains("chunk 1:"), "Live writes no \"chunk 1:\": a rule that waits for it never lets a prompt go");
    let lower = text.to_lowercase();
    assert!(
        lower.contains("live takes prompts") && lower.contains("send at once"),
        "the prompt says that in director mode Live already takes prompts"
    );
}

/// The case of 22.11 23:53 replayed with the real model on a copy of the real director thread, forked through the
/// turn before and kept in memory only (the conversation itself is not touched): the same history, Live starting,
/// and my request for a house in a winter forest. The director must answer with a marker for Live. A fresh thread
/// sent the marker even under the old prompt: what held it back was the history, so the replay keeps it.
/// TUTOR_DIRECTOR_PROMPT names another prompt file (the one before the fix, to see the failure).
///     TUTOR_CODEX_EXE=<codex.exe> cargo test --release -p brain --test director_prompt -- --ignored --nocapture
#[tokio::test]
#[ignore = "Uses the locally signed-in Codex CLI, the model service and the recorded thread of 22.11"]
async fn the_director_sends_a_marker_while_live_is_starting() {
    use brain::codex::{Begin, Codex};
    use brain::protocol::Ev;
    let exe = std::env::var("TUTOR_CODEX_EXE").expect("set TUTOR_CODEX_EXE");
    let prompt = std::env::var("TUTOR_DIRECTOR_PROMPT").map(|p| fs::read_to_string(p).unwrap()).unwrap_or_else(|_| director());
    let case: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/director-2026-11-22.json")).unwrap()).unwrap();
    let d = tempfile::tempdir().unwrap();
    let begin = Begin::Fork { thread: case["thread"].as_str().unwrap(), last_turn: case["last_turn"].as_str().unwrap() };
    let cwd = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    // the model and effort of the recorded thread (gpt-6.1-sol, high), unless named otherwise
    let model = std::env::var("TUTOR_CODEX_MODEL").unwrap_or_else(|_| "gpt-6.1-sol".into());
    let effort = std::env::var("TUTOR_CODEX_EFFORT").unwrap_or_else(|_| "high".into());
    let (c, mut rx) = Codex::start_with(Path::new(&exe), Some(&model), Some(effort), &cwd, &prompt, begin, "read-only", &d.path().join("stderr.log"))
        .await
        .unwrap();
    // what the tutor sends now while Live listens: its own line that Live takes prompts, then my words
    let ready = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/modes/director/live-ready.txt")).unwrap();
    c.send(&format!("{}\n{}", ready.trim(), case["message"].as_str().unwrap())).await.unwrap();
    let mut text = String::new();
    let done = tokio::time::timeout(std::time::Duration::from_secs(240), async {
        while let Some(e) = rx.recv().await {
            match e {
                Ev::Text(t) => text += &t,
                Ev::TurnDone { error } => {
                    eprintln!("turn done, error {error:?}");
                    return;
                }
                Ev::ToolCall { name, args } => eprintln!("tool {name}: {}", args["command"].to_string().chars().take(300).collect::<String>()),
                _ => {}
            }
        }
    })
    .await;
    c.kill().await;
    assert!(done.is_ok(), "no answer in 240 s");
    eprintln!("the director said: {text}");
    assert!(text.contains("[[live"), "no marker for Live: {text}");
}

/// What is not about the video goes to the assistant: the director writes only the mode marker, the tutor hands my
/// words over (session.rs hand_back).
#[test]
fn the_director_hands_what_is_not_about_the_video_to_the_assistant() {
    assert!(director().contains("[[mode: assistant]]"), "the director gives such a phrase back with [[mode: assistant]]");
}
