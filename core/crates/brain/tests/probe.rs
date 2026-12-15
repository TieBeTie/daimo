//! An own model by its address and key only: the models of the server are listed (`GET /models`), each gets one short
//! request, and only those that answered with text stay, each marked whether it calls tools. A local fake server, no
//! real network.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use brain::api::{probe_all, ProbeCfg, Probed};
use serde_json::{json, Value};

/// The request line and the body of one request.
fn read_request(stream: &mut TcpStream) -> (String, Value) {
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut reader = BufReader::new(&mut *stream);
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    let mut length = 0;
    loop {
        let mut line = String::new();
        assert!(reader.read_line(&mut line).unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    (first, if body.is_empty() { Value::Null } else { serde_json::from_slice(&body).unwrap() })
}

fn answer(stream: &mut TcpStream, body: &Value) {
    let text = body.to_string();
    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
}

/// What each model of the fake server does with a request.
fn reply(model: &str, with_tools: bool) -> Value {
    let message = match (model, with_tools) {
        ("calls-tools", true) => json!({"role": "assistant", "content": null, "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "ping", "arguments": "{}"}}]}),
        ("silent", _) => json!({"role": "assistant", "content": ""}),
        _ => json!({"role": "assistant", "content": "OK"}),
    };
    json!({"choices": [{"index": 0, "message": message, "finish_reason": "stop"}]})
}

#[test]
fn only_the_models_that_answer_with_text_are_listed_and_tool_calling_is_marked() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (busy, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let keys = Arc::new(std::sync::Mutex::new(Vec::new()));
    {
        let (busy, most, keys) = (busy.clone(), most.clone(), keys.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (busy, most, keys) = (busy.clone(), most.clone(), keys.clone());
                std::thread::spawn(move || {
                    let mut stream = stream.unwrap();
                    let (line, body) = read_request(&mut stream);
                    if line.starts_with("GET /v1/models ") {
                        answer(&mut stream, &json!({"object": "list", "data": [
                            {"id": "calls-tools"}, {"id": "text-only"}, {"id": "silent"}, {"id": "slow"}
                        ]}));
                        return;
                    }
                    assert!(line.starts_with("POST /v1/chat/completions "), "{line}");
                    let now = busy.fetch_add(1, Ordering::SeqCst) + 1;
                    most.fetch_max(now, Ordering::SeqCst);
                    let model = body["model"].as_str().unwrap().to_string();
                    keys.lock().unwrap().push(body["max_tokens"].clone());
                    assert_eq!(body["messages"][0]["role"], "user");
                    std::thread::sleep(Duration::from_millis(if model == "slow" { 3000 } else { 60 }));
                    busy.fetch_sub(1, Ordering::SeqCst);
                    answer(&mut stream, &reply(&model, body.get("tools").is_some()));
                });
            }
        });
    }
    let cfg = ProbeCfg {
        prompt: "Say OK.".into(), tool_prompt: "Call the tool ping.".into(), tool_name: "ping".into(),
        max_tokens: 7, concurrency: 2, timeout_s: 1.0,
    };
    let started = Instant::now();
    let ping = json!({"type": "function", "function": {"name": "ping", "parameters": {"type": "object", "properties": {"note": {"type": "string"}}}}});
    let found = probe_all(&url, Some("secret"), &cfg, &[ping]).unwrap();
    assert_eq!(found, vec![
        Probed { id: "calls-tools".into(), tools: true, why: None },
        Probed { id: "text-only".into(), tools: false, why: Some("no call of ping: OK".into()) },
    ], "the silent model and the one past its timeout are left out, in the order of the server");
    assert!(started.elapsed() < Duration::from_secs(3), "a model past its timeout does not hold the list");
    assert!(most.load(Ordering::SeqCst) <= 2, "no more requests at once than the config allows");
    assert!(keys.lock().unwrap().iter().all(|n| n == 7), "the length of the answer comes from the config");
}

#[test]
fn a_server_that_lists_nothing_says_why() {
    let cfg = ProbeCfg { prompt: "x".into(), tool_prompt: "x".into(), tool_name: "ping".into(), max_tokens: 1, concurrency: 1, timeout_s: 1.0 };
    let error = probe_all("http://127.0.0.1:9/v1", None, &cfg, &[]).unwrap_err();
    assert!(error.contains("models"), "{error}");
}

/// One tool list for the API schema, the marker grammar of the prompt and the check of the core (code.md): a marker
/// takes the arguments of its tool in their order, a boolean by its name, or a JSON object.
#[test]
fn a_marker_takes_the_arguments_of_its_tool_in_their_order() {
    use brain::api::{marker_args, tool_grammar};
    let run = json!({"type":"function","function":{"name":"run","description":"Run a PowerShell command.","parameters":{"type":"object",
        "properties":{"command":{"type":"string"},"yes":{"type":"boolean"}},"required":["command"],"additionalProperties":false}},"order":["command","yes"]});
    let read = json!({"type":"function","function":{"name":"read","description":"Read lines.","parameters":{"type":"object",
        "properties":{"path":{"type":"string"},"start":{"type":"integer","minimum":1},"count":{"type":"integer","minimum":1}},"required":["path"],"additionalProperties":false}},"order":["path","start","count"]});
    let edit = json!({"type":"function","function":{"name":"edit","description":"Replace text.","parameters":{"type":"object",
        "properties":{"path":{"type":"string"},"old":{"type":"string"},"new":{"type":"string"}},"required":["path","old","new"],"additionalProperties":false}},"order":["path","old","new"]});
    assert_eq!(marker_args(&run, "Get-Content a | Select -First 3").unwrap(), json!({"command": "Get-Content a | Select -First 3"}), "a pipe is not an argument");
    assert_eq!(marker_args(&run, "Remove-Item x.txt | yes").unwrap(), json!({"command": "Remove-Item x.txt", "yes": true}), "the person's yes by its name");
    assert_eq!(marker_args(&read, "src/a.rs | 10 | 5").unwrap(), json!({"path": "src/a.rs", "start": 10, "count": 5}));
    assert_eq!(marker_args(&read, r#"{"path": "b.rs"}"#).unwrap(), json!({"path": "b.rs"}));
    assert_eq!(marker_args(&edit, "a.rs | x = 1 | x = 2 | 3").unwrap(), json!({"path": "a.rs", "old": "x = 1", "new": "x = 2 | 3"}), "the last takes the rest");
    assert!(marker_args(&read, "a.rs | ten").is_err(), "a number is a number");
    // the demo (2026-12-05): `[[edit: attention_check.py | |]]` made an empty file and was refused «missing argument:
    // new». An empty piece after the last bar is the empty value of a required argument, nothing for an optional one.
    assert_eq!(marker_args(&edit, "a.py | |").unwrap(), json!({"path": "a.py", "old": "", "new": ""}), "an empty file");
    assert_eq!(marker_args(&edit, "a.py | x = 1 |").unwrap(), json!({"path": "a.py", "old": "x = 1", "new": ""}), "a fragment removed");
    assert_eq!(marker_args(&read, "a.rs |").unwrap(), json!({"path": "a.rs"}), "an optional one stays unset");
    let grammar = tool_grammar(&[run, read]);
    assert!(grammar.contains("[[run: command [| yes]]]") && grammar.contains("Run a PowerShell command."), "{grammar}");
    assert!(grammar.contains("[[read: path [| start] [| count]]]"), "{grammar}");
}

/// Demo 3 (2026-12-03): a table written by [[edit]] came out as one line, `| Норма |  | --- | --- |`, since the pieces
/// between the bars were trimmed and joined again with spaces. The last argument is the rest of the marker as written:
/// its lines, its bars and the spaces of its cells stay, only its own ends are trimmed.
#[test]
fn the_last_argument_keeps_its_lines_and_bars_as_written() {
    use brain::api::marker_args;
    let edit = json!({"type":"function","function":{"name":"edit","description":"Replace text.","parameters":{"type":"object",
        "properties":{"path":{"type":"string"},"old":{"type":"string"},"new":{"type":"string"}},"required":["path","old","new"],"additionalProperties":false}},"order":["path","old","new"]});
    let run = json!({"type":"function","function":{"name":"run","description":"Run a PowerShell command.","parameters":{"type":"object",
        "properties":{"command":{"type":"string"},"yes":{"type":"boolean"}},"required":["command"],"additionalProperties":false}},"order":["command","yes"]});
    let table = "Текст.\n\n| Показатель | Норма |\n|---|---|\n| Абсолютная ликвидность | не меньше 20 |\n\nДальше.";
    let new = |arg: &str| marker_args(&edit, arg).unwrap()["new"].as_str().unwrap().to_string();
    assert_eq!(new(&format!("a.md | Текст. | {table}")), table, "a table keeps its rows");
    assert_eq!(new("a.md | x | | a |  | b |"), "| a |  | b |", "an empty cell keeps its two spaces");
    assert_eq!(new("a.md | x |\n| A |\n|---|\n"), "| A |\n|---|", "a table right after the bar, its own ends trimmed");
    assert_eq!(new("a.md | x | один\n\nдва"), "один\n\nдва", "lines without bars as before");
    assert_eq!(marker_args(&edit, "a.md |  x = 1  | y").unwrap()["old"], "x = 1", "the arguments before the last are trimmed");
    assert_eq!(marker_args(&run, "Get-ChildItem |\n  Select Name | yes").unwrap(), json!({"command": "Get-ChildItem |\n  Select Name", "yes": true}),
        "a command over lines keeps them, the yes after it is still the yes");
}
