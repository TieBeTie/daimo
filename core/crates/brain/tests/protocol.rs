use brain::protocol::{Ev, Parser};

/// A real turn of `claude -p` (haiku): "one, two", a Read of win.ini, "three". Private details taken out.
const TURN: &str = include_str!("fixtures/turn-with-tool.jsonl");

fn events() -> Vec<Ev> {
    let mut p = Parser::new();
    TURN.lines().flat_map(|l| p.line(l)).collect()
}

#[test]
fn a_turn_with_a_tool_call_reads_in_order() {
    let ev = events();
    assert_eq!(ev[0], Ev::Init { session_id: "00000000-0000-4000-8000-000000000001".into() });
    let text: String = ev.iter().filter_map(|e| if let Ev::Text(t) = e { Some(t.as_str()) } else { None }).collect();
    assert_eq!(text, "one, twothree");
    let call = ev.iter().find_map(|e| if let Ev::ToolCall { name, args } = e { Some((name, args)) } else { None });
    let (name, args) = call.unwrap();
    assert_eq!(name, "Read");
    assert_eq!(args["file_path"], "C:/Windows/win.ini");
    assert_eq!(ev.iter().filter(|e| matches!(e, Ev::MessageStart { .. })).count(), 2);
    assert_eq!(ev.last(), Some(&Ev::TurnDone { error: None }));
}

/// The talk of 2026-12-13: Daimo asked for bypassPermissions and the conversation ran in «default», then in «auto»,
/// and nothing in its log said so. The mode Claude Code names in a system line reaches the program.
#[test]
fn the_permission_mode_claude_reports_is_an_event() {
    let mut p = Parser::new();
    let init = p.line(r#"{"type":"system","subtype":"init","session_id":"s1","permissionMode":"default"}"#);
    assert_eq!(init, [Ev::Init { session_id: "s1".into() }, Ev::Mode("default".into())]);
    let status = p.line(r#"{"type":"system","subtype":"status","status":null,"permissionMode":"auto"}"#);
    assert_eq!(status, [Ev::Compacting(false), Ev::Mode("auto".into())]);
    assert_eq!(p.line(r#"{"type":"system","subtype":"status","status":"compacting"}"#), [Ev::Compacting(true)]);
}

/// The talk of 2026-12-13 in English Socrates: the conversation grew from 26 to 99 thousand tokens, and the block of
/// the cards (every 6000) went in at 26 phrases of 26. The result line sums the requests of a turn, so a turn with
/// three tool rounds counted the conversation three times and the next turn looked like a compaction. The size of
/// the conversation is the input of the last request of the turn.
#[test]
fn the_tokens_of_a_turn_are_those_of_its_last_request() {
    let start = |cached: u64| format!(r#"{{"type":"stream_event","event":{{"type":"message_start","message":{{"model":"m","usage":{{"input_tokens":10,"cache_creation_input_tokens":90,"cache_read_input_tokens":{cached}}}}}}}}}"#);
    let result = r#"{"type":"result","is_error":false,"usage":{"input_tokens":30,"cache_creation_input_tokens":270,"cache_read_input_tokens":96000}}"#;
    let mut p = Parser::new();
    let mut ev = Vec::new();
    for line in [start(31_000), start(32_000), start(33_000), result.to_string()] {
        ev.extend(p.line(&line));
    }
    let usage: Vec<&Ev> = ev.iter().filter(|e| matches!(e, Ev::Usage { .. })).collect();
    assert_eq!(usage, [&Ev::Usage { input_tokens: 33_100 }]);
    assert_eq!(ev.last(), Some(&Ev::TurnDone { error: None }));
}

/// The night talk of 2026-12-13: after each phrase cut before its first request the full reminder went in again, and
/// the cards with the next phrase (4 times at 20:38, 20:58, 21:13, 21:22 UTC). Such a turn ends with a result whose
/// usage is not the size of the conversation, and a smaller size reads as a compaction. A turn without a request
/// says nothing about the size.
#[test]
fn a_turn_cut_before_its_first_request_reports_no_tokens() {
    let start = r#"{"type":"stream_event","event":{"type":"message_start","message":{"model":"m","usage":{"input_tokens":10,"cache_creation_input_tokens":90,"cache_read_input_tokens":190000}}}}"#;
    let mut p = Parser::new();
    p.line(start);
    assert_eq!(p.line(r#"{"type":"result","is_error":false,"usage":{"input_tokens":0}}"#)[0], Ev::Usage { input_tokens: 190_100 });
    for cut in [r#"{"type":"result","is_error":true,"result":"","usage":{"input_tokens":0,"cache_creation_input_tokens":0,"cache_read_input_tokens":0}}"#, r#"{"type":"result","is_error":true,"result":"","usage":{"input_tokens":3,"cache_read_input_tokens":500}}"#] {
        assert_eq!(p.line(cut), vec![Ev::TurnDone { error: Some(String::new()) }]);
    }
}

#[test]
fn the_tool_name_comes_before_its_arguments() {
    let ev = events();
    let start = ev.iter().position(|e| matches!(e, Ev::ToolStart(n) if n == "Read")).unwrap();
    let call = ev.iter().position(|e| matches!(e, Ev::ToolCall { .. })).unwrap();
    assert!(start < call);
    assert!(matches!(ev[call + 1], Ev::BlockEnd));
}

#[test]
fn an_error_result_carries_its_text() {
    let mut p = Parser::new();
    let ev = p.line(r#"{"type":"result","subtype":"error","is_error":true,"result":"Failed to authenticate"}"#);
    assert_eq!(ev, vec![Ev::TurnDone { error: Some("Failed to authenticate".into()) }]);
}

#[test]
fn the_answer_to_remote_control() {
    let mut p = Parser::new();
    let line = r#"{"type":"control_response","response":{"subtype":"success","request_id":"rc_1","response":{"session_url":"https://claude.ai/code/x"}}}"#;
    let ev = p.line(line);
    let [Ev::Control { request_id, response }] = ev.as_slice() else { panic!("{ev:?}") };
    assert_eq!(request_id, "rc_1");
    assert_eq!(response["response"]["session_url"], "https://claude.ai/code/x");
}

#[test]
fn noise_is_ignored() {
    let mut p = Parser::new();
    assert!(p.line("not json").is_empty());
    assert!(p.line(r#"{"type":"rate_limit_event"}"#).is_empty());
}
