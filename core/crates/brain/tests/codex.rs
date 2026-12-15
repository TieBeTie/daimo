use brain::codex::{events, session_file};
use brain::protocol::Ev;
use serde_json::json;

#[tokio::test]
#[ignore = "Uses the locally signed-in Codex CLI and model service"]
async fn real_codex_remembers_after_restart() {
    use brain::codex::Codex;
    async fn reply(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Ev>) -> (String, String) {
        tokio::time::timeout(std::time::Duration::from_secs(120), async {
            let (mut id, mut text) = (String::new(), String::new());
            while let Some(e) = rx.recv().await {
                match e {
                    Ev::Init { session_id } => id = session_id,
                    Ev::Text(s) => text.push_str(&s),
                    Ev::TurnDone { error } => {
                        assert_eq!(error, None);
                        return (id, text);
                    }
                    _ => {}
                }
            }
            panic!("Codex disconnected")
        })
        .await
        .expect("Codex response timed out")
    }
    let exe = std::env::var("TUTOR_CODEX_EXE").expect("set TUTOR_CODEX_EXE");
    let d = tempfile::tempdir().unwrap();
    let log = d.path().join("stderr.log");
    let system = "Answer briefly. Do not use any tools. Remember the user's secret word.";
    let (c, mut rx) = Codex::start(
        std::path::Path::new(&exe),
        Some("gpt-6.1-sol"),
        Some("low".into()),
        d.path(),
        system,
        None,
        "read-only",
        &log,
    )
    .await
    .unwrap();
    c.send("Remember the word marmalade. Reply only OK.").await.unwrap();
    let (id, answer) = reply(&mut rx).await;
    assert!(!id.is_empty());
    assert!(answer.contains("OK"), "{answer}");
    c.kill().await;
    let (c, mut rx) = Codex::start(
        std::path::Path::new(&exe),
        Some("gpt-6.1-sol"),
        Some("low".into()),
        d.path(),
        system,
        Some(&id),
        "read-only",
        &log,
    )
    .await
    .unwrap();
    c.send("What was the secret word? Reply with only the word.").await.unwrap();
    let (resumed, answer) = reply(&mut rx).await;
    assert_eq!(id, resumed);
    assert!(answer.to_lowercase().contains("marmalade"), "{answer}");
    c.send("Write a very long essay about prime numbers, at least 5000 words.").await.unwrap();
    c.interrupt().await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), reply(&mut rx))
        .await
        .expect("interrupt must stop generation promptly");
    c.send("Reply only READY.").await.unwrap();
    let (_, answer) = reply(&mut rx).await;
    assert!(answer.contains("READY"), "{answer}");
    c.kill().await;
    while let Some(e) = rx.recv().await {
        assert!(
            !matches!(e, Ev::TurnDone { error: Some(_) }),
            "normal shutdown must not be reported as a model failure: {e:?}"
        );
    }
}

#[test]
fn streams_speech_without_reading_reasoning_or_duplicating_completed_text() {
    assert_eq!(
        events(&json!({"method":"item/agentMessage/delta","params":{"delta":"Hello"}})),
        vec![Ev::Text("Hello".into())]
    );
    assert!(events(&json!({"method":"item/reasoning/textDelta","params":{"delta":"private"}})).is_empty());
    assert_eq!(
        events(&json!({"method":"item/reasoning/summaryTextDelta","params":{"delta":"Checking the file"}})),
        vec![Ev::Thinking("Checking the file".into())]
    );
    assert_eq!(
        events(&json!({"method":"item/completed","params":{"item":{"type":"agentMessage","text":"Hello"}}})),
        vec![Ev::BlockEnd]
    );
}

#[test]
fn finishes_failed_and_interrupted_turns() {
    for status in ["completed", "interrupted"] {
        assert_eq!(
            events(&json!({"method":"turn/completed","params":{"turn":{"status":status}}})),
            vec![Ev::TurnDone { error: None }]
        );
    }
    assert_eq!(
        events(&json!({"method":"turn/completed","params":{"turn":{"status":"failed","error":{"message":"limit"}}}})),
        vec![Ev::TurnDone { error: Some("limit".into()) }]
    );
}

#[test]
fn codex_sessions_never_overwrite_claude_or_other_modes() {
    let root = std::path::Path::new("state");
    assert_ne!(session_file(root, "assistant"), brain::prompt::session_file(root, "assistant"));
    assert_ne!(session_file(root, "assistant"), session_file(root, "director"));
}
