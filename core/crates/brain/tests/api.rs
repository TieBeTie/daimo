//! The own model over an OpenAI-compatible API, against a little server on localhost that streams a chat completion
//! as the real ones do (server-sent events, `data: {...}` lines, `data: [DONE]`).
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

use brain::api::{Api, ApiCfg};
use brain::protocol::Ev;

/// Serves `turns` requests, each answered with the pieces of `reply`; returns the bodies it was sent.
fn server(turns: usize, reply: &'static [&'static str]) -> (String, std::thread::JoinHandle<Vec<serde_json::Value>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", l.local_addr().unwrap());
    let h = std::thread::spawn(move || {
        let mut bodies = Vec::new();
        for _ in 0..turns {
            let (mut s, _) = l.accept().unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut len = 0;
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
                if line == "\r\n" {
                    break;
                }
            }
            let mut body = vec![0; len];
            r.read_exact(&mut body).unwrap();
            bodies.push(serde_json::from_slice(&body).unwrap());
            let mut out = String::from("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
            for piece in reply {
                out += &format!("data: {}\n\n", serde_json::json!({"choices": [{"delta": {"content": piece}}]}));
            }
            out += "data: [DONE]\n\n";
            s.write_all(out.as_bytes()).unwrap();
        }
        bodies
    });
    (url, h)
}

async fn turn(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Ev>) -> String {
    let mut text = String::new();
    while let Some(e) = rx.recv().await {
        match e {
            Ev::Text(t) => text += &t,
            Ev::TurnDone { error } => {
                assert_eq!(error, None);
                return text;
            }
            _ => {}
        }
    }
    panic!("the stream ended without a turn done")
}

#[tokio::test]
async fn the_answer_streams_in_pieces_and_the_conversation_is_kept_across_a_restart() {
    let (url, served) = server(2, &["Да, ", "слышу."]);
    let d = tempfile::tempdir().unwrap();
    let cfg = ApiCfg { base_url: url, model: "local-model".into(), key: None, max_history: 60, system: "Be brief.".into(), tool_rounds: 16, research: Default::default() };
    let (api, mut rx) = Api::start(cfg.clone(), d.path(), None).unwrap();
    let id = match rx.recv().await {
        Some(Ev::Init { session_id }) => session_id,
        other => panic!("first comes the conversation's id, not {other:?}"),
    };
    api.send("Слышно?").await.unwrap();
    assert_eq!(turn(&mut rx).await, "Да, слышу.");
    drop(api);
    let (api, mut rx) = Api::start(cfg, d.path(), Some(&id)).unwrap();
    assert!(matches!(rx.recv().await, Some(Ev::Init { session_id }) if session_id == id), "the same conversation goes on");
    api.send("А теперь?").await.unwrap();
    turn(&mut rx).await;
    let bodies = served.join().unwrap();
    assert_eq!(bodies[0]["model"], "local-model");
    assert_eq!(bodies[0]["stream"], true);
    let roles = |b: &serde_json::Value| b["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(roles(&bodies[0]), ["system", "user"]);
    assert_eq!(roles(&bodies[1]), ["system", "user", "assistant", "user"], "the conversation so far goes with the new message");
    assert_eq!(bodies[1]["messages"][2]["content"], "Да, слышу.");
}

#[tokio::test]
async fn a_server_that_cannot_be_reached_ends_the_turn_with_its_error() {
    let d = tempfile::tempdir().unwrap();
    let cfg = ApiCfg { base_url: "http://127.0.0.1:9/v1".into(), model: "m".into(), key: None, max_history: 60, system: String::new(), tool_rounds: 16, research: Default::default() };
    let (api, mut rx) = Api::start(cfg, d.path(), None).unwrap();
    let _ = rx.recv().await;
    api.send("x").await.unwrap();
    loop {
        match rx.recv().await {
            Some(Ev::TurnDone { error }) => {
                assert!(error.is_some_and(|e| e.contains("api")), "the reason is said");
                break;
            }
            Some(_) => {}
            None => panic!("no turn done"),
        }
    }
}
