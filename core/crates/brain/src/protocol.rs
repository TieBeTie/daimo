//! One line of stream-json in, what the model did out. No process here, so it is tested on a saved conversation.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum Ev {
    /// the process is up; the conversation's id, to resume it after a restart
    Init { session_id: String },
    /// the model begins a message (also unasked, when a background task reports)
    MessageStart { model: Option<String> },
    /// a piece of the answer's text
    Text(String),
    /// a piece of the reasoning of a thinking model: shown folded in the chat, never spoken
    Thinking(String),
    /// a tool call begins: its name
    ToolStart(String),
    /// a tool call is written out: its name and arguments
    ToolCall { name: String, args: Value },
    ToolResult { name: String, result: Value },
    /// a block of the message ended: whatever speech is held back may go
    BlockEnd,
    /// the input tokens the provider counted for this turn, cached ones included: the real side of the handoff metric
    Usage { input_tokens: u64 },
    /// the turn is over; an error text when it failed
    TurnDone { error: Option<String> },
    /// the answer to a control request this program sent
    Control { request_id: String, response: Value },
    /// the conversation is being compacted (true), or that is over (false)
    Compacting(bool),
    /// the permission mode Claude Code says it runs in (a system line names it)
    Mode(String),
}

/// Keeps the tool call whose arguments are still arriving.
#[derive(Debug, Default)]
pub struct Parser {
    tool: Option<(String, String)>,
    /// the input tokens of the last request of the turn (its message_start): the size of the conversation. The result
    /// line sums every request of the turn, so a turn with tool rounds counts the conversation several times.
    last_request: Option<u64>,
    /// the stream names its requests: then a turn without one (cut before the model was asked) says nothing about
    /// the size of the conversation, and the usage of its result is not read
    names_requests: bool,
}

/// The input tokens of a usage object, cached ones included; None when it names none.
fn input_tokens(u: &Value) -> Option<u64> {
    ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"].iter().filter_map(|k| u[*k].as_u64()).reduce(|a, b| a + b)
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

impl Parser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn line(&mut self, line: &str) -> Vec<Ev> {
        let Ok(v) = serde_json::from_str::<Value>(line) else { return Vec::new() };
        let mode = (v["type"] == "system").then(|| v["permissionMode"].as_str()).flatten().map(|m| Ev::Mode(m.into()));
        let mut out = match v["type"].as_str() {
            Some("system") if v["subtype"] == "init" => vec![Ev::Init { session_id: text(&v["session_id"]) }],
            Some("system") if v["subtype"] == "status" => vec![Ev::Compacting(v["status"] == "compacting")],
            Some("system") if v["subtype"] == "compact_boundary" => vec![Ev::Compacting(false)],
            Some("result") => {
                let error = v["is_error"].as_bool().unwrap_or(false).then(|| text(&v["result"]));
                let counted = self.last_request.take().or_else(|| if self.names_requests { None } else { input_tokens(&v["usage"]) });
                counted.map(|input_tokens| Ev::Usage { input_tokens }).into_iter().chain([Ev::TurnDone { error }]).collect()
            }
            Some("control_response") => {
                let r = &v["response"];
                vec![Ev::Control { request_id: text(&r["request_id"]), response: r.clone() }]
            }
            Some("stream_event") => self.stream_event(&v["event"], &v["parent_tool_use_id"]),
            _ => Vec::new(),
        };
        out.extend(mode);
        out
    }

    fn stream_event(&mut self, e: &Value, parent: &Value) -> Vec<Ev> {
        match e["type"].as_str() {
            Some("message_start") => {
                // a request of a subagent is not this conversation
                if parent.is_null() {
                    self.last_request = input_tokens(&e["message"]["usage"]).or(self.last_request);
                    self.names_requests |= self.last_request.is_some();
                }
                vec![Ev::MessageStart { model: e["message"]["model"].as_str().map(String::from) }]
            }
            Some("content_block_start") if e["content_block"]["type"] == "tool_use" => {
                let name = text(&e["content_block"]["name"]);
                self.tool = Some((name.clone(), String::new()));
                vec![Ev::ToolStart(name)]
            }
            Some("content_block_delta") => {
                let d = &e["delta"];
                match d["type"].as_str() {
                    Some("text_delta") => vec![Ev::Text(text(&d["text"]))],
                    // the reasoning goes to the chat piece by piece, as the words do
                    Some("thinking_delta") => vec![Ev::Thinking(text(&d["thinking"]))],
                    Some("input_json_delta") => {
                        if let Some((_, args)) = self.tool.as_mut() {
                            args.push_str(d["partial_json"].as_str().unwrap_or_default());
                        }
                        Vec::new()
                    }
                    _ => Vec::new(),
                }
            }
            Some("content_block_stop") => {
                let mut out = Vec::new();
                if let Some((name, args)) = self.tool.take() {
                    let args = serde_json::from_str(if args.is_empty() { "{}" } else { &args }).unwrap_or(Value::Null);
                    out.push(Ev::ToolCall { name, args });
                }
                out.push(Ev::BlockEnd);
                out
            }
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_reasoning_is_emitted_before_the_block_ends() {
        let mut parser = Parser::new();
        for piece in ["Checking", " the result"] {
            let line = serde_json::json!({"type":"stream_event","event":{
                "type":"content_block_delta","delta":{"type":"thinking_delta","thinking":piece}
            }}).to_string();
            assert_eq!(parser.line(&line), [Ev::Thinking(piece.into())]);
        }
    }

    #[test]
    fn compaction_starts_with_a_status_and_ends_with_the_boundary_or_another_status() {
        let mut p = Parser::new();
        assert_eq!(p.line(r#"{"type":"system","subtype":"status","status":"compacting"}"#), [Ev::Compacting(true)]);
        assert_eq!(p.line(r#"{"type":"system","subtype":"compact_boundary","compact_metadata":{}}"#), [Ev::Compacting(false)]);
        assert_eq!(p.line(r#"{"type":"system","subtype":"status","status":null}"#), [Ev::Compacting(false)]);
        assert_eq!(p.line(r#"{"type":"system","subtype":"hook_started"}"#), []);
    }
}

#[cfg(test)]
mod usage_tests {
    use super::*;

    /// The input tokens the provider counted for a turn, before its end: the real side of the handoff metric.
    #[test]
    fn the_result_of_a_turn_gives_its_input_tokens_first() {
        let line = r#"{"type":"result","is_error":false,"result":"ok","usage":{"input_tokens":12,"cache_creation_input_tokens":30,"cache_read_input_tokens":100,"output_tokens":5}}"#;
        assert_eq!(Parser::new().line(line), vec![Ev::Usage { input_tokens: 142 }, Ev::TurnDone { error: None }]);
        assert_eq!(Parser::new().line(r#"{"type":"result","is_error":false,"result":"ok"}"#), vec![Ev::TurnDone { error: None }]);
    }
}
