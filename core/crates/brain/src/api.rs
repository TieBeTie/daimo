//! OpenAI-compatible chat transport. The host supplies the tools and executes the requests made by the model.
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::protocol::Ev;

#[derive(Debug, Clone)]
pub struct ApiCfg {
    pub base_url: String,
    pub model: String,
    pub key: Option<String>,
    pub max_history: usize,
    pub system: String,
    /// how many rounds of tool calls one turn may take (config.json tool_harness.tool_rounds)
    pub tool_rounds: usize,
    pub research: ResearchLimits,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct ResearchLimits {
    pub tokens: u64,
    pub answer_reserve: u64,
    pub requests: usize,
}

impl Default for ResearchLimits {
    fn default() -> Self {
        Self { tokens: 24_000, answer_reserve: 4_000, requests: 8 }
    }
}

#[derive(Default)]
struct ResearchTurn {
    active: bool,
    spent: u64,
    requests: usize,
    reusable: std::collections::HashMap<(String, String), Option<&'static str>>,
}

impl ResearchTurn {
    fn limit_reached(&self, limits: &ResearchLimits) -> bool {
        self.active && (self.requests >= limits.requests ||
            self.spent >= limits.tokens.saturating_sub(limits.answer_reserve))
    }

    fn run_web(&mut self, name: &str, args: Value, limits: &ResearchLimits, run: impl FnOnce(Value) -> Value) -> Value {
        self.active = true;
        if self.limit_reached(limits) {
            return json!({"ok":false,"reason":"research_budget","next":"Answer with the evidence collected so far and say what remains unverified."});
        }
        let key = (name.to_owned(), args.to_string());
        if let Some(reason) = self.reusable.get(&key) {
            return json!({"ok":reason.is_none(),"reason":reason,"repeated":true,
                "detail":"Use the result already returned for this request."});
        }
        self.requests += 1;
        let result = run(args);
        let reason = match result["reason"].as_str() {
            Some("no_match") => Some("no_match"),
            Some("unreadable") => Some("unreadable"),
            _ => None,
        };
        if result["ok"] == true || reason.is_some() {
            self.reusable.insert(key, reason);
        }
        result
    }
}

fn is_web_tool(name: &str) -> bool {
    matches!(name, "web_search" | "web_fetch")
}

fn token_estimate(text_bytes: usize) -> u64 {
    text_bytes.div_ceil(4) as u64
}

type ToolHandler = dyn Fn(&str, Value, &AtomicBool) -> Value + Send + Sync;

#[derive(Clone)]
pub struct ApiTools {
    definitions: Vec<Value>,
    handle: Arc<ToolHandler>,
}

impl ApiTools {
    pub fn new(definitions: Vec<Value>, handle: impl Fn(&str, Value, &AtomicBool) -> Value + Send + Sync + 'static) -> Self {
        Self { definitions, handle: Arc::new(handle) }
    }

    /// The tools as the server gets them (server_schema).
    pub fn schema(&self) -> Vec<Value> {
        server_schema(&self.definitions)
    }

    /// The tools with the order of their markers, for the tool grammar of a prompt.
    pub fn definitions(&self) -> &[Value] {
        &self.definitions
    }

    /// Why a call would be refused before it runs (an unknown name, a wrong argument), None when it may run.
    pub fn run_checked(&self, name: &str, args: &Value) -> Option<String> {
        let Some(entry) = self.definitions.iter().find(|entry| entry["function"]["name"].as_str() == Some(name)) else {
            return Some(format!("unknown tool: {name}"));
        };
        invalid_arguments(&entry["function"]["parameters"], args)
    }

    /// A call checked against its tool's schema and run: an unknown name or a wrong argument never reaches the handler.
    pub fn run(&self, name: &str, args: Value, stop: &AtomicBool) -> Value {
        let Some(entry) = self.definitions.iter().find(|entry| entry["function"]["name"].as_str() == Some(name)) else {
            return json!({"ok": false, "error": format!("unknown tool: {name}")});
        };
        if let Some(error) = invalid_arguments(&entry["function"]["parameters"], &args) {
            return json!({"ok": false, "error": error});
        }
        (self.handle)(name, args, stop)
    }
}

/// Tools as a server gets them: without the order of their markers, which is Daimo's own, and without
/// `additionalProperties`, which Gemini's OpenAI compatibility refuses («Unknown name "additionalProperties"»). The core
/// still refuses an unknown argument by the full definition (invalid_arguments).
pub fn server_schema(definitions: &[Value]) -> Vec<Value> {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(o) => {
                o.remove("additionalProperties");
                o.values_mut().for_each(strip);
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    definitions.iter().map(|d| {
        let mut d = d.clone();
        if let Some(o) = d.as_object_mut() {
            o.remove("order");
        }
        strip(&mut d);
        d
    }).collect()
}

/// The parameters of a tool in the order of a marker: (name, type, required). A JSON object keeps no order, so a tool
/// names it beside its schema (`"order"`, never sent to the server); without it the required ones come first.
fn parameters_of(tool: &Value) -> Vec<(String, String, bool)> {
    let p = &tool["function"]["parameters"];
    let required: Vec<&str> = p["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let mut names: Vec<&str> = tool["order"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if names.is_empty() {
        names = required.clone();
        names.extend(p["properties"].as_object().into_iter().flatten().map(|(n, _)| n.as_str()).filter(|n| !required.contains(n)));
    }
    names.into_iter()
        .map(|name| (name.to_string(), p["properties"][name]["type"].as_str().unwrap_or("string").to_string(), required.contains(&name)))
        .collect()
}

/// The arguments of a marker of the tool grammar, `[[NAME: ARGS]]`, as the object its schema checks: a JSON object as
/// it is, else the values in the order of the schema split by `|`, a boolean written by its name at the end
/// (`| yes`), the last value taking the rest (a command keeps its pipes).
pub fn marker_args(tool: &Value, arg: &str) -> Result<Value, String> {
    let arg = arg.trim();
    if arg.starts_with('{') {
        return serde_json::from_str::<Value>(arg).ok().filter(Value::is_object).ok_or_else(|| "arguments: expected a JSON object".into());
    }
    let params = parameters_of(tool);
    // untrimmed: the last argument is the rest of the marker as written, a table's rows and cells included
    let mut pieces: Vec<&str> = arg.split('|').collect();
    let mut args = serde_json::Map::new();
    while let Some(flag) = pieces.last().and_then(|last| params.iter().find(|(name, kind, _)| kind == "boolean" && name.eq_ignore_ascii_case(last.trim()))) {
        args.insert(flag.0.clone(), Value::Bool(true));
        pieces.pop();
    }
    let values: Vec<&(String, String, bool)> = params.iter().filter(|(_, kind, _)| kind != "boolean").collect();
    for (i, (name, kind, required)) in values.iter().enumerate() {
        // an empty piece after the last bar: the empty value of a required argument (`[[edit: a.py | |]]` makes an
        // empty file), nothing for an optional one (`[[read: a.rs |]]`)
        if pieces.is_empty() || (pieces.len() == 1 && pieces[0].trim().is_empty() && !required) {
            break;
        }
        let piece = if i + 1 == values.len() { pieces.drain(..).collect::<Vec<_>>().join("|") } else { pieces.remove(0).to_string() };
        let piece = piece.trim().to_string();
        let value = match kind.as_str() {
            "integer" => Value::from(piece.parse::<i64>().map_err(|_| format!("{name} must be an integer"))?),
            _ => Value::String(piece),
        };
        args.insert(name.clone(), value);
    }
    Ok(Value::Object(args))
}

/// The lines of the prompt for the tool grammar, made from the same list as the API schema: each tool as its marker,
/// `[[NAME: ARG [| OPTIONAL]]]`, and its description.
pub fn tool_grammar(tools: &[Value]) -> String {
    tools.iter().map(|tool| {
        let args: Vec<String> = parameters_of(tool).into_iter().enumerate()
            .map(|(i, (name, _, required))| match (i, required) {
                (0, true) => name,
                (0, false) => format!("[{name}]"),
                (_, true) => format!("| {name}"),
                (_, false) => format!("[| {name}]"),
            })
            .collect();
        format!("- [[{}: {}]]: {}", tool["function"]["name"].as_str().unwrap_or_default(), args.join(" "), tool["function"]["description"].as_str().unwrap_or_default())
    }).collect::<Vec<_>>().join("\n")
}

fn invalid_arguments(parameters: &Value, args: &Value) -> Option<String> {
    let fields = args.as_object()?;
    for name in parameters["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if !fields.contains_key(name) {
            return Some(format!("missing argument: {name}"));
        }
    }
    let properties = parameters["properties"].as_object();
    for (name, value) in fields {
        let Some(rule) = properties.and_then(|properties| properties.get(name)) else {
            if parameters["additionalProperties"] == false {
                return Some(format!("unknown argument: {name}"));
            }
            continue;
        };
        match rule["type"].as_str() {
            Some("string") if !value.is_string() => return Some(format!("{name} must be a string")),
            Some("integer") if !value.is_i64() && !value.is_u64() => return Some(format!("{name} must be an integer")),
            Some("boolean") if !value.is_boolean() => return Some(format!("{name} must be true or false")),
            _ => {}
        }
        if value.as_f64().zip(rule["minimum"].as_f64()).is_some_and(|(value, min)| value < min) {
            return Some(format!("{name} is below its minimum"));
        }
    }
    None
}

pub struct Api {
    cfg: ApiCfg,
    tools: Option<ApiTools>,
    history: Arc<Mutex<Vec<Value>>>,
    file: PathBuf,
    tx: mpsc::UnboundedSender<Ev>,
    active: Arc<Mutex<Option<Arc<AtomicBool>>>>,
}

/// Where a conversation is kept: one file per id in the tutor's state folder.
pub fn history_file(state: &Path, id: &str) -> PathBuf {
    state.join(format!("voice-api-{id}.json"))
}

impl Api {
    pub fn start(cfg: ApiCfg, state: &Path, resume: Option<&str>) -> Result<(Self, mpsc::UnboundedReceiver<Ev>), String> {
        Self::start_with_tools(cfg, state, resume, None)
    }

    pub fn start_with_tools(
        cfg: ApiCfg, state: &Path, resume: Option<&str>, tools: Option<ApiTools>,
    ) -> Result<(Self, mpsc::UnboundedReceiver<Ev>), String> {
        let id = match resume {
            Some(id) if history_file(state, id).is_file() => id.to_string(),
            _ => format!("api-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())),
        };
        let file = history_file(state, &id);
        if !file.is_file() {
            std::fs::create_dir_all(state).and_then(|_| std::fs::write(&file, b"[]"))
                .map_err(|error| format!("api history: {error}"))?;
        }
        let history = std::fs::read_to_string(&file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        let (tx, rx) = mpsc::unbounded_channel();
        let _ = tx.send(Ev::Init { session_id: id });
        Ok((Self { cfg, tools, history: Arc::new(Mutex::new(history)), file, tx, active: Arc::default() }, rx))
    }

    pub async fn send(&self, text: &str) -> Result<(), String> {
        self.send_input(text, None, true).await
    }

    pub async fn send_without_tools(&self, text: &str) -> Result<(), String> {
        self.send_input(text, None, false).await
    }

    pub(crate) async fn send_image(&self, text: &str, png_base64: &str) -> Result<(), String> {
        self.send_input(text, Some(png_base64), true).await
    }

    async fn send_input(&self, text: &str, image: Option<&str>, allow_tools: bool) -> Result<(), String> {
        let stop = Arc::new(AtomicBool::new(false));
        let mut running = self.active.lock().unwrap();
        if let Some(previous) = running.replace(stop.clone()) {
            previous.store(true, Ordering::SeqCst);
        }
        let mut messages = {
            let mut history = self.history.lock().unwrap();
            history.push(json!({"role":"user","content":text}));
            let from = history.len().saturating_sub(self.cfg.max_history.max(1));
            // Keep the start of the turn if the limit falls inside a block of calls/results.
            let from = (0..=from).rev().find(|&i| history[i]["role"] == "user").unwrap_or(from);
            std::iter::once(json!({"role":"system","content":self.cfg.system}))
                .chain(history[from..].iter().cloned()).collect::<Vec<_>>()
        };
        if let (Some(image), Some(last)) = (image, messages.last_mut()) {
            last["content"] = json!([
                {"type":"text","text":text},
                {"type":"image_url","image_url":{"url":format!("data:image/png;base64,{image}")}},
            ]);
        }
        let (cfg, tools, history, file, tx, active) = (
            self.cfg.clone(), self.tools.clone().filter(|_| allow_tools), self.history.clone(),
            self.file.clone(), self.tx.clone(), self.active.clone(),
        );
        drop(running);
        tokio::task::spawn_blocking(move || {
            let _ = tx.send(Ev::MessageStart { model: Some(cfg.model.clone()) });
            let initial = messages.len();
            let error = run_turn(&cfg, tools.as_ref(), &mut messages, &stop, &tx).err();
            let mut running = active.lock().unwrap();
            if running.as_ref().is_some_and(|current| Arc::ptr_eq(current, &stop)) {
                let mut history = history.lock().unwrap();
                history.extend(messages.drain(initial..));
                if let Ok(out) = serde_json::to_string(&*history) {
                    let _ = std::fs::write(&file, out);
                }
                let _ = tx.send(Ev::BlockEnd);
                let _ = tx.send(Ev::TurnDone { error });
                *running = None;
            }
        });
        Ok(())
    }

    pub async fn interrupt(&self) -> Result<(), String> {
        if let Some(stop) = self.active.lock().unwrap().as_ref() {
            stop.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    pub fn alive(&mut self) -> bool { true }

    pub async fn kill(self) {
        let _ = self.interrupt().await;
    }
}

/// A call of the model: its id, tool and arguments, and what else the server put beside them, which goes back with
/// it (Gemini's `extra_content` with the thought signature, without which its next request is refused).
#[derive(Default)]
struct ToolCall {
    id: String,
    name: String,
    arguments: String,
    extra: serde_json::Map<String, Value>,
}

fn run_turn(
    cfg: &ApiCfg, tools: Option<&ApiTools>, messages: &mut Vec<Value>, stop: &AtomicBool, tx: &mpsc::UnboundedSender<Ev>,
) -> Result<(), String> {
    let mut research = ResearchTurn::default();
    for round in 0..=cfg.tool_rounds {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        // the reasoning kept beside a reply is the chat's to show, never the server's to read again
        let sent: Vec<Value> = messages.iter().map(|m| {
            let mut m = m.clone();
            if let Some(o) = m.as_object_mut() {
                o.remove("reasoning");
            }
            m
        }).collect();
        let finish = research.active && (research.limit_reached(&cfg.research) || round == cfg.tool_rounds);
        let mut sent = sent;
        if finish {
            let note = "The web research budget is exhausted. Give the best answer from the existing evidence, cite its URLs, and identify any important uncertainty.";
            if let Some(system) = sent.first_mut().filter(|m| m["role"] == "system") {
                system["content"] = json!(format!("{}\n\n{note}", system["content"].as_str().unwrap_or_default()));
            } else {
                sent.insert(0, json!({"role":"system","content":note}));
            }
        }
        let mut body = json!({"model":cfg.model,"messages":sent,"stream":true});
        if let Some(tools) = tools.filter(|_| !finish) {
            body["tools"] = json!(tools.schema());
        }
        let body = body.to_string();
        let (text, calls, thinking, usage) = stream(cfg, &body, stop, tx)?;
        let output_bytes = text.len() + thinking.len() + calls.iter().map(|call| call.name.len() + call.arguments.len()).sum::<usize>();
        research.spent = research.spent.saturating_add(usage.0.unwrap_or_else(|| token_estimate(body.len())))
            .saturating_add(usage.1.unwrap_or_else(|| token_estimate(output_bytes)));
        let with_reasoning = |mut m: Value| {
            if !thinking.is_empty() {
                m["reasoning"] = json!(thinking);
            }
            m
        };
        if finish || calls.is_empty() || stop.load(Ordering::SeqCst) {
            if !text.is_empty() {
                messages.push(with_reasoning(json!({"role":"assistant","content":text})));
            }
            return Ok(());
        }
        let tools = tools.ok_or("api: the model requested tools that are not configured")?;
        if round == cfg.tool_rounds {
            return Err("api: the tool limit for this turn was reached".into());
        }
        let calls_json: Vec<_> = calls.iter().map(|call| {
            let mut sent = json!({"id":call.id,"type":"function","function":{"name":call.name,"arguments":call.arguments}});
            for (key, value) in &call.extra {
                sent[key] = value.clone();
            }
            sent
        }).collect();
        let content = if text.is_empty() { Value::Null } else { Value::String(text) };
        let mut exchange = vec![with_reasoning(json!({"role":"assistant","content":content,"tool_calls":calls_json}))];
        for call in calls {
            let result = if stop.load(Ordering::SeqCst) {
                json!({"ok":false,"error":"cancelled"})
            } else if let Ok(args @ Value::Object(_)) = serde_json::from_str(&call.arguments) {
                let _ = tx.send(Ev::ToolStart(call.name.clone()));
                let _ = tx.send(Ev::ToolCall { name: call.name.clone(), args: args.clone() });
                if is_web_tool(&call.name) {
                    research.run_web(&call.name, args, &cfg.research, |args| tools.run(&call.name, args, stop))
                } else {
                    tools.run(&call.name, args, stop)
                }
            } else {
                json!({"ok":false,"error":"invalid arguments: expected a JSON object"})
            };
            let _ = tx.send(Ev::ToolResult { name: call.name, result: result.clone() });
            exchange.push(json!({"role":"tool","tool_call_id":call.id,"content":result.to_string()}));
        }
        messages.extend(exchange);
    }
    Ok(())
}

/// How Gemma's reasoning ends: `</thought>`, or the end of its thought channel `<channel|>`.
const GEMMA_CLOSE: &[&str] = &["</thought>", "<channel|>"];

/// The openings a thinking model wraps its reasoning in when it writes it into the content, each with what may close
/// it: `<think>` (Qwen, DeepSeek) and Gemma's forms. Google's «Gemma 4 Prompt Formatting» puts the reasoning between
/// `<|channel>thought` and `<channel|>`. Over Gemini's OpenAI-compatible endpoint gemma-4-26b-a4b-it wrote
/// «<thought The user wants me to …», a tag without its `>` (tester t-858dd2be, 2026-11-28).
const THOUGHT_TAGS: [(&str, &[&str]); 5] = [
    ("<think>", &["</think>"]),
    ("<thought>", GEMMA_CLOSE),
    ("<thought ", GEMMA_CLOSE),
    ("<thought
", GEMMA_CLOSE),
    ("<|channel>thought", GEMMA_CLOSE),
];

/// The content of a stream split into reasoning (true) and words (false) by [`THOUGHT_TAGS`], a tag cut across two
/// pieces held back until it is whole.
#[derive(Debug, Default)]
pub struct Thought {
    close: Option<&'static [&'static str]>,
    held: String,
}

/// How much of the end of `text` may be the start of one of `tags`.
fn partial(text: &str, tags: &[&str]) -> usize {
    tags.iter().filter_map(|t| (1..t.len()).rev().find(|&n| text.ends_with(&t[..n]))).max().unwrap_or(0)
}

fn push_part(out: &mut Vec<(bool, String)>, thinking: bool, text: &str) {
    if text.is_empty() {
        return;
    }
    match out.last_mut() {
        Some((k, last)) if *k == thinking => last.push_str(text),
        _ => out.push((thinking, text.to_string())),
    }
}

impl Thought {
    pub fn feed(&mut self, piece: &str) -> Vec<(bool, String)> {
        self.held.push_str(piece);
        let mut out = Vec::new();
        loop {
            match self.close {
                Some(closes) => match closes.iter().filter_map(|c| self.held.find(c).map(|at| (at, c.len()))).min() {
                    Some((at, len)) => {
                        push_part(&mut out, true, &self.held[..at]);
                        self.held.drain(..at + len);
                        self.close = None;
                    }
                    None => {
                        let keep = partial(&self.held, closes);
                        let done: String = self.held.drain(..self.held.len() - keep).collect();
                        push_part(&mut out, true, &done);
                        return out;
                    }
                },
                None => match THOUGHT_TAGS.iter().filter_map(|(o, c)| self.held.find(o).map(|at| (at, *o, *c))).min_by_key(|x| x.0) {
                    Some((at, open, close)) => {
                        push_part(&mut out, false, &self.held[..at]);
                        self.held.drain(..at + open.len());
                        self.close = Some(close);
                    }
                    None => {
                        let keep = partial(&self.held, &THOUGHT_TAGS.map(|(o, _)| o));
                        let done: String = self.held.drain(..self.held.len() - keep).collect();
                        push_part(&mut out, false, &done);
                        return out;
                    }
                },
            }
        }
    }

    /// What is held back at the end of the stream, of the kind it was in.
    pub fn flush(&mut self) -> Vec<(bool, String)> {
        let mut out = Vec::new();
        push_part(&mut out, self.close.take().is_some(), &std::mem::take(&mut self.held));
        out
    }
}

/// One streamed request: the answer's words, the tool calls, and the reasoning of a thinking model (its
/// `reasoning_content` or `reasoning`, a Gemini thought part, a [`THOUGHT_TAGS`] block), sent as Ev::Thinking.
fn stream(cfg: &ApiCfg, body: &str, stop: &AtomicBool, tx: &mpsc::UnboundedSender<Ev>) -> Result<(String, Vec<ToolCall>, String, (Option<u64>, Option<u64>)), String> {
    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let req = authorised(agent.post(&url), cfg.key.as_deref()).header("Content-Type", "application/json");
    let mut response = req.send(body.as_bytes()).map_err(|error| format!("api: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("api: {}", refused(response.status().as_u16(), &response.body_mut().read_to_string().unwrap_or_default())));
    }
    let mut text = String::new();
    let (mut thought, mut thinking) = (Thought::default(), String::new());
    let said = |parts: Vec<(bool, String)>, text: &mut String, thinking: &mut String| {
        for (is_thinking, part) in parts {
            if is_thinking {
                thinking.push_str(&part);
                let _ = tx.send(Ev::Thinking(part));
            } else {
                text.push_str(&part);
                let _ = tx.send(Ev::Text(part));
            }
        }
    };
    let mut usage = (None, None);
    let mut calls = BTreeMap::<u64, ToolCall>::new();
    let mut complete = false;
    for line in BufReader::new(response.body_mut().as_reader()).lines() {
        if stop.load(Ordering::SeqCst) {
            return Ok((text, Vec::new(), thinking, usage));
        }
        let line = line.map_err(|_| "api: the answer broke off")?;
        let Some(data) = line.strip_prefix("data:").map(str::trim) else { continue };
        if data == "[DONE]" {
            complete = true;
            break;
        }
        let Ok(event) = serde_json::from_str::<Value>(data) else { continue };
        if let Some(error) = event["error"]["message"].as_str() {
            return Err(format!("api: {error}"));
        }
        if let Some(input_tokens) = event["usage"]["prompt_tokens"].as_u64() {
            usage.0 = Some(input_tokens);
            let _ = tx.send(Ev::Usage { input_tokens });
        }
        if let Some(output_tokens) = event["usage"]["completion_tokens"].as_u64() {
            usage.1 = Some(output_tokens);
        }
        let choice = &event["choices"][0];
        let delta = &choice["delta"];
        if let Some(reasoning) = delta["reasoning_content"].as_str().or(delta["reasoning"].as_str()).filter(|r| !r.is_empty()) {
            said(vec![(true, reasoning.to_string())], &mut text, &mut thinking);
        }
        if let Some(piece) = delta["content"].as_str().filter(|piece| !piece.is_empty()) {
            // Gemini's compatibility marks a thought part beside its content (not checked against a live server)
            let parts = if delta["extra_content"]["google"]["thought"] == true { vec![(true, piece.to_string())] } else { thought.feed(piece) };
            said(parts, &mut text, &mut thinking);
        }
        if let Some(parts) = delta["tool_calls"].as_array() {
            for (at, part) in parts.iter().enumerate() {
                // Gemini's OpenAI compatibility sends each call whole and may leave out `index`: its place in the
                // list of this event, after the calls already read, names it then
                let index = part["index"].as_u64().unwrap_or_else(|| calls.len() as u64 + at as u64);
                let call = calls.entry(index).or_default();
                if let Some(id) = part["id"].as_str() { call.id.push_str(id); }
                if let Some(name) = part["function"]["name"].as_str() { call.name.push_str(name); }
                if let Some(args) = part["function"]["arguments"].as_str() { call.arguments.push_str(args); }
                for (key, value) in part.as_object().into_iter().flatten().filter(|(k, _)| !matches!(k.as_str(), "index" | "id" | "type" | "function")) {
                    call.extra.insert(key.clone(), value.clone());
                }
            }
        }
        match choice["finish_reason"].as_str() {
            Some("tool_calls" | "stop") => complete = true,
            Some("length" | "content_filter") if !calls.is_empty() => return Err("api: an unfinished tool call was discarded".into()),
            _ => {}
        }
    }
    said(thought.flush(), &mut text, &mut thinking);
    let mut calls: Vec<_> = calls.into_values().collect();
    // a call that came without an id gets one of its own: the result names its call by it
    for (i, call) in calls.iter_mut().enumerate().filter(|(_, call)| call.id.is_empty() && !call.name.is_empty()) {
        call.id = format!("call_{i}");
    }
    let distinct: std::collections::HashSet<_> = calls.iter().map(|call| &call.id).collect();
    if !calls.is_empty() && (!complete || distinct.len() != calls.len() || calls.iter().any(|call| call.id.is_empty() || call.name.is_empty())) {
        return Err("api: an unfinished or invalid tool call was discarded".into());
    }
    Ok((text, calls, thinking, usage))
}

/// How the models of a server are tried when an own model is added by its address and key (config.json `api_probe`):
/// the short request and its answer length, the request asking for a call of the tool `tool_name`, how many models
/// are tried at once and how long each may take.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct ProbeCfg {
    pub prompt: String,
    pub tool_prompt: String,
    pub tool_name: String,
    pub max_tokens: u32,
    pub concurrency: usize,
    pub timeout_s: f64,
}

/// A model that answered with text, whether it called the tool when asked, and when it did not, why: the server's
/// words when it refused the request, for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probed {
    pub id: String,
    pub tools: bool,
    pub why: Option<String>,
}

/// A refused request in the server's own words: its status and the message of its error, as OpenAI writes it
/// (`{"error": {"message"}}`) or as Gemini does (`[{"error": {"message"}}]`), else the start of its body.
fn refused(status: u16, body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or_default();
    let message = v["error"]["message"].as_str().or(v[0]["error"]["message"].as_str()).map(str::to_string)
        .unwrap_or_else(|| body.chars().take(300).collect());
    format!("{status}: {}", message.trim())
}

fn agent(timeout_s: f64) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Duration::try_from_secs_f64(timeout_s).ok()).http_status_as_error(false).build().into()
}

fn authorised<B>(req: ureq::RequestBuilder<B>, key: Option<&str>) -> ureq::RequestBuilder<B> {
    match key.filter(|key| !key.is_empty()) {
        Some(key) => req.header("Authorization", &format!("Bearer {key}")),
        None => req,
    }
}

/// The models the server names (OpenAI-compatible `GET /models`), in its order.
pub fn list_models(base_url: &str, key: Option<&str>, timeout_s: f64) -> Result<Vec<String>, String> {
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    let mut response = authorised(agent(timeout_s).get(&url), key).call().map_err(|error| format!("api models: {error}"))?;
    let text = response.body_mut().read_to_string().map_err(|error| format!("api models: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("api models: {}", refused(response.status().as_u16(), &text)));
    }
    let list: Value = serde_json::from_str(&text).map_err(|error| format!("api models: {error}"))?;
    Ok(list["data"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str().map(String::from)).collect())
}

/// One short request without streaming: its message, or why it failed (the server's words when it refused).
fn ask_once(base_url: &str, key: Option<&str>, body: &Value, timeout_s: f64) -> Result<Value, String> {
    let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
    let req = authorised(agent(timeout_s).post(&url), key).header("Content-Type", "application/json");
    let mut response = req.send(body.to_string().as_bytes()).map_err(|e| e.to_string())?;
    let text = response.body_mut().read_to_string().map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(refused(response.status().as_u16(), &text));
    }
    let answer: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(answer["choices"][0]["message"].clone())
}

/// One model tried: None when it gave no text, else whether it called the tool `cfg.tool_name` when asked to. The
/// request carries `tools`, Daimo's own tools by the schema a turn sends (server_schema), so that a schema the server
/// refuses shows here and not first in a turn.
pub fn probe_model(base_url: &str, key: Option<&str>, model: &str, cfg: &ProbeCfg, tools: &[Value]) -> Option<Probed> {
    let ask = |content: &str| json!({"model": model, "messages": [{"role": "user", "content": content}], "max_tokens": cfg.max_tokens, "stream": false});
    let said = |m: &Value, field: &str| m[field].as_str().is_some_and(|t| !t.trim().is_empty());
    let message = ask_once(base_url, key, &ask(&cfg.prompt), cfg.timeout_s).ok()?;
    // a thinking model may spend its few tokens on its reasoning: that is text too
    if !said(&message, "content") && !said(&message, "reasoning_content") {
        return None;
    }
    let mut body = ask(&cfg.tool_prompt);
    body["tools"] = json!(server_schema(tools));
    let (tools, why) = match ask_once(base_url, key, &body, cfg.timeout_s) {
        Ok(m) if m["tool_calls"].as_array().is_some_and(|calls| calls.iter().any(|c| c["function"]["name"] == cfg.tool_name.as_str())) => (true, None),
        Ok(m) => (false, Some(format!("no call of {}: {}", cfg.tool_name, m["content"].as_str().unwrap_or_default().chars().take(200).collect::<String>()))),
        Err(e) => (false, Some(e)),
    };
    Some(Probed { id: model.to_string(), tools, why })
}

/// A step of a check of a server, as it goes: the models it names, then each model with what it answered (None: no
/// text, it leaves the list).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    Listed(Vec<String>),
    Done(String, Option<Probed>),
}

/// Every model of the server tried, `cfg.concurrency` at once, with Daimo's `tools`: those that answered with text,
/// in the server's order.
pub fn probe_all(base_url: &str, key: Option<&str>, cfg: &ProbeCfg, tools: &[Value]) -> Result<Vec<Probed>, String> {
    probe_all_live(base_url, key, cfg, tools, &|_| {})
}

/// [`probe_all`] with each step sent to `on` as it comes: the whole list first, then every model when it is done.
pub fn probe_all_live(base_url: &str, key: Option<&str>, cfg: &ProbeCfg, tools: &[Value], on: &(dyn Fn(&Probe) + Sync)) -> Result<Vec<Probed>, String> {
    let models = list_models(base_url, key, cfg.timeout_s)?;
    on(&Probe::Listed(models.clone()));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let found = Mutex::new(vec![None; models.len()]);
    std::thread::scope(|scope| {
        for _ in 0..cfg.concurrency.clamp(1, models.len().max(1)) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some(model) = models.get(i) else { break };
                let probed = probe_model(base_url, key, model, cfg, tools);
                on(&Probe::Done(model.clone(), probed.clone()));
                found.lock().unwrap()[i] = probed;
            });
        }
    });
    Ok(found.into_inner().unwrap().into_iter().flatten().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    #[test]
    fn unexpected_arguments_never_reach_the_handler() {
        let tools = ApiTools::new(vec![json!({"type":"function","function":{"name":"read_file","parameters":{
            "properties":{"path":{"type":"string"},"start":{"type":"integer","minimum":1}},
            "required":["path"],"additionalProperties":false
        }}})], |_,_,_| panic!("invalid arguments reached the tool"));
        let stop = AtomicBool::new(false);
        for args in [json!({}), json!({"path":"demo","start":0}), json!({"path":"demo","force":true})] {
            assert_eq!(tools.run("read_file", args, &stop)["ok"], false);
        }
    }

    fn exchange(stream: &mut TcpStream, events: &[Value]) -> Value {
        stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let mut reader = BufReader::new(&mut *stream);
        let mut length = None;
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" { break; }
            if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                length = Some(value.trim().parse::<usize>().unwrap());
            }
        }
        let mut body = vec![0; length.unwrap()];
        reader.read_exact(&mut body).unwrap();
        let mut output: String = events.iter().map(|event| format!("data: {event}\n\n")).collect();
        output.push_str("data: [DONE]\n\n");
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{output}", output.len()).unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    #[test]
    fn web_research_reuses_results_and_closes_the_budget_for_further_requests() {
        let limits = ResearchLimits { tokens: 100, answer_reserve: 20, requests: 2 };
        let mut turn = ResearchTurn::default();
        let first = json!({"query":"source"});
        assert_eq!(turn.run_web("web_search", first.clone(), &limits, |_| json!({"ok":true}))["ok"], true);
        assert_eq!(turn.run_web("web_search", first, &limits, |_| panic!("duplicate call"))["repeated"], true);
        assert_eq!(turn.requests, 1);
        turn.spent = 80;
        assert!(turn.limit_reached(&limits));
        assert_eq!(turn.run_web("web_fetch", json!({"url":"https://example.org"}), &limits, |_| panic!("over budget"))["reason"], "research_budget");
    }

    #[test]
    fn exhausted_web_budget_asks_for_an_answer_without_tools() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let call = json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"web-1","type":"function",
                "function":{"name":"web_search","arguments":"{}"}}]},"finish_reason":"tool_calls"}]});
            let mut first = listener.accept().unwrap().0;
            let body = exchange(&mut first, &[call, json!({"usage":{"prompt_tokens":10,"completion_tokens":3}})]);
            assert!(body["tools"].is_array());
            let mut final_request = listener.accept().unwrap().0;
            let body = exchange(&mut final_request, &[json!({"choices":[{"delta":{"content":"Answer"},"finish_reason":"stop"}]})]);
            assert!(body.get("tools").is_none());
            assert!(body["messages"][0]["content"].as_str().unwrap().contains("web research budget"));
            assert!(body["messages"].as_array().unwrap().iter().any(|m| m["role"] == "tool"
                && m["content"].as_str().unwrap_or_default().contains("example.org")));
        });
        let tools = ApiTools::new(vec![json!({"type":"function","function":{"name":"web_search","parameters":{"type":"object"}}})],
            |_, _, _| json!({"ok":true,"url":"https://example.org"}));
        let cfg = ApiCfg { base_url: url, model:"dummy".into(), key:None, max_history:4, system:"system".into(),
            tool_rounds:4, research: ResearchLimits { requests:1, ..Default::default() } };
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut messages = vec![json!({"role":"system","content":"system"}),json!({"role":"user","content":"Find the source"})];
        run_turn(&cfg, Some(&tools), &mut messages, &AtomicBool::new(false), &tx).unwrap();
        assert_eq!(messages.last().unwrap()["content"], "Answer");
        server.join().unwrap();
    }

    /// The number of tool rounds in one turn comes from the config (tool_harness.tool_rounds), not from the code.
    #[tokio::test]
    async fn the_tool_rounds_of_a_turn_are_bounded_by_the_config() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let call = json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"read_file","arguments":"{}"}}]},"finish_reason":"tool_calls"}]});
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let mut stream = listener.accept().unwrap().0;
                exchange(&mut stream, std::slice::from_ref(&call));
            }
        });
        let state = tempfile::tempdir().unwrap();
        let tools = ApiTools::new(vec![json!({"type":"function","function":{"name":"read_file","parameters":{"type":"object"}}})], |_, _, _| json!({"ok": true}));
        let cfg = ApiCfg { base_url: url, model: "dummy".into(), key: None, max_history: 4, system: "system".into(), tool_rounds: 1, research: ResearchLimits::default() };
        let (api, mut events) = Api::start_with_tools(cfg, state.path(), None, Some(tools)).unwrap();
        api.send("Loop").await.unwrap();
        let error = tokio::time::timeout(std::time::Duration::from_secs(8), async {
            while let Some(event) = events.recv().await {
                if let Ev::TurnDone { error } = event {
                    return error;
                }
            }
            None
        }).await.unwrap();
        assert!(error.is_some_and(|e| e.contains("tool limit")), "one round allowed, the second call is refused");
        server.join().unwrap();
    }

    /// What Gemini's OpenAI compatibility refuses, as its errors read in the reports: a schema key it does not know
    /// (`additionalProperties`), an object parameter without properties, a call sent back without the thought
    /// signature it gave. None: the request passes.
    fn gemini_refuses(body: &Value) -> Option<String> {
        fn walk(v: &Value, out: &mut Option<String>) {
            match v {
                Value::Object(o) => {
                    if o.contains_key("additionalProperties") {
                        *out = Some("Invalid JSON payload received. Unknown name \"additionalProperties\" at 'tools[0].function_declarations[0].parameters': Cannot find field.".into());
                    }
                    if o.get("type") == Some(&json!("object")) && o.get("properties").is_some_and(|p| p.as_object().is_some_and(|p| p.is_empty())) {
                        *out = Some("* GenerateContentRequest.tools[0].function_declarations[0].parameters.properties: should be non-empty for OBJECT type".into());
                    }
                    o.values().for_each(|x| walk(x, out));
                }
                Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
                _ => {}
            }
        }
        let mut out = None;
        walk(&body["tools"], &mut out);
        let unsigned = body["messages"].as_array().into_iter().flatten().flat_map(|m| m["tool_calls"].as_array().into_iter().flatten())
            .any(|c| c["extra_content"]["google"]["thought_signature"].as_str().is_none());
        if unsigned {
            out = Some("Function call is missing a thought_signature in functionCall parts.".into());
        }
        out
    }

    /// One request to a server that behaves like Gemini's OpenAI compatibility: a 400 with Gemini's array of errors
    /// for what it refuses, else the events as a stream (or `plain` as one answer). The request comes back.
    fn gemini(stream: &mut TcpStream, events: &[Value], plain: Option<Value>) -> Value {
        stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let mut reader = BufReader::new(&mut *stream);
        let mut length = None;
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" { break; }
            if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                length = Some(value.trim().parse::<usize>().unwrap());
            }
        }
        let mut body = vec![0; length.unwrap()];
        reader.read_exact(&mut body).unwrap();
        let request: Value = serde_json::from_slice(&body).unwrap();
        let (status, kind, output) = match (gemini_refuses(&request), plain) {
            (Some(why), _) => ("400 Bad Request", "application/json", json!([{"error": {"code": 400, "message": why, "status": "INVALID_ARGUMENT"}}]).to_string()),
            (None, Some(answer)) => ("200 OK", "application/json", answer.to_string()),
            (None, None) => {
                let mut output: String = events.iter().map(|event| format!("data: {event}\n\n")).collect();
                output.push_str("data: [DONE]\n\n");
                ("200 OK", "text/event-stream", output)
            }
        };
        write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{output}", output.len()).unwrap();
        request
    }

    /// A tool of Daimo's shape: unknown arguments refused by the core, an integer with its minimum.
    fn daimo_tool() -> Value {
        json!({"type":"function","function":{"name":"run","description":"Run a command.","parameters":{"type":"object",
            "properties":{"command":{"type":"string"},"count":{"type":"integer","minimum":1}},"required":["command"],"additionalProperties":false}},
            "order":["command","count"]})
    }

    /// Gemini through its OpenAI compatibility (the tester's harness, 2026-11-29): the tools go without the key it
    /// refuses, a streamed call without `index` is read, its thought signature goes back with it, and the next
    /// request passes. Daimo still refuses an unknown argument itself.
    #[tokio::test]
    async fn a_gemini_like_server_gets_a_schema_it_takes_and_its_signed_call_back() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut first = listener.accept().unwrap().0;
            let call = json!({"choices":[{"delta":{"role":"assistant","tool_calls":[{"id":"function-call-1","type":"function",
                "function":{"name":"run","arguments":"{\"command\":\"cargo test\"}"},"extra_content":{"google":{"thought_signature":"c2ln"}}}]},
                "finish_reason":"stop","index":0}]});
            let request = gemini(&mut first, &[call], None);
            assert!(request["tools"][0]["function"]["parameters"].get("additionalProperties").is_none(), "{request}");
            assert_eq!(request["tools"][0]["function"]["parameters"]["properties"]["count"]["minimum"], 1);
            let mut second = listener.accept().unwrap().0;
            let request = gemini(&mut second, &[json!({"choices":[{"delta":{"content":"Tests passed."},"finish_reason":"stop"}]})], None);
            let messages = request["messages"].as_array().unwrap();
            assert_eq!(messages[2]["tool_calls"][0]["extra_content"]["google"]["thought_signature"], "c2ln", "the signature goes back");
            assert_eq!(messages[3]["tool_call_id"], "function-call-1");
        });
        let state = tempfile::tempdir().unwrap();
        let ran = Arc::new(AtomicBool::new(false));
        let seen = ran.clone();
        let tools = ApiTools::new(vec![daimo_tool()], move |name, args, _| {
            assert_eq!((name, args["command"].as_str()), ("run", Some("cargo test")));
            seen.store(true, Ordering::SeqCst);
            json!({"ok": true, "exit_code": 0})
        });
        let cfg = ApiCfg { base_url: url, model: "gemini-3-flash".into(), key: None, max_history: 8, system: "system".into(), tool_rounds: 4, research: ResearchLimits::default() };
        let (api, mut events) = Api::start_with_tools(cfg, state.path(), None, Some(tools.clone())).unwrap();
        api.send("Run the tests").await.unwrap();
        let error = tokio::time::timeout(std::time::Duration::from_secs(8), async {
            while let Some(event) = events.recv().await {
                if let Ev::TurnDone { error } = event {
                    return error;
                }
            }
            Some("TurnDone was missing".into())
        }).await.unwrap();
        assert!(error.is_none(), "{error:?}");
        assert!(ran.load(Ordering::SeqCst), "the command ran");
        server.join().unwrap();
        assert_eq!(tools.run("run", json!({"command": "x", "force": true}), &AtomicBool::new(false))["ok"], false, "the core still refuses an unknown argument");
    }

    /// A request the server refuses ends the turn with the server's own words, so that the log names the cause.
    #[tokio::test]
    async fn a_refused_request_ends_the_turn_with_the_servers_words() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut first = listener.accept().unwrap().0;
            let _ = gemini(&mut first, &[], None);
        });
        let state = tempfile::tempdir().unwrap();
        // tools whose schema the server refuses whatever Daimo strips: an object without properties
        let tools = ApiTools::new(vec![json!({"type":"function","function":{"name":"ping","parameters":{"type":"object","properties":{}}}})], |_, _, _| json!({}));
        let cfg = ApiCfg { base_url: url, model: "gemini-2.5-flash".into(), key: None, max_history: 8, system: "system".into(), tool_rounds: 4, research: ResearchLimits::default() };
        let (api, mut events) = Api::start_with_tools(cfg, state.path(), None, Some(tools)).unwrap();
        api.send("hi").await.unwrap();
        let error = tokio::time::timeout(std::time::Duration::from_secs(8), async {
            while let Some(event) = events.recv().await {
                if let Ev::TurnDone { error } = event {
                    return error;
                }
            }
            None
        }).await.unwrap();
        assert!(error.as_deref().is_some_and(|e| e.contains("400") && e.contains("should be non-empty for OBJECT type")), "{error:?}");
        server.join().unwrap();
    }

    /// The check of a model asks for a call of one of the very tools Daimo will send, by the same schema: a server
    /// like Gemini takes it and the model keeps its tools. A refusal is kept with the server's words.
    #[test]
    fn the_probe_asks_for_a_call_of_daimos_own_tool_and_keeps_why_it_failed() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let text = json!({"choices":[{"message":{"role":"assistant","content":"OK"}}]});
            let call = json!({"choices":[{"message":{"role":"assistant","tool_calls":[{"id":"c","type":"function","function":{"name":"run","arguments":"{\"command\":\"echo\"}"}}]}}]});
            let mut s = listener.accept().unwrap().0;
            gemini(&mut s, &[], Some(text.clone()));
            let mut s = listener.accept().unwrap().0;
            let request = gemini(&mut s, &[], Some(call));
            assert_eq!(request["tools"][0]["function"]["name"], "run", "{request}");
            let mut s = listener.accept().unwrap().0;
            gemini(&mut s, &[], Some(text));
            let mut s = listener.accept().unwrap().0;
            gemini(&mut s, &[], None);
        });
        let cfg = ProbeCfg { prompt: "Reply OK".into(), tool_prompt: "Call run".into(), tool_name: "run".into(), max_tokens: 8, concurrency: 1, timeout_s: 5.0 };
        let probed = probe_model(&base, None, "gemini-3-flash", &cfg, &[daimo_tool()]).unwrap();
        assert!(probed.tools && probed.why.is_none(), "{probed:?}");
        let bad = json!({"type":"function","function":{"name":"run","parameters":{"type":"object","properties":{}}}});
        let probed = probe_model(&base, None, "gemini-3-flash", &cfg, &[bad]).unwrap();
        assert!(!probed.tools && probed.why.as_deref().is_some_and(|w| w.contains("non-empty")), "{probed:?}");
        server.join().unwrap();
    }

    /// The check of a server is told as it goes: the whole list it names first, then each model when its probe is
    /// done, one that gave no text with None.
    #[test]
    fn the_check_of_a_server_tells_its_list_first_then_each_model() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut first, mut length) = (String::new(), 0usize);
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" { break; }
                    if let Some(v) = line.to_lowercase().strip_prefix("content-length:") { length = v.trim().parse().unwrap(); }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let out = if first.contains("/models") {
                    json!({"data": [{"id": "a"}, {"id": "b"}]})
                } else {
                    let asked: Value = serde_json::from_slice(&body).unwrap();
                    let content = if asked["model"] == "a" { "OK" } else { "" };
                    json!({"choices":[{"message":{"role":"assistant","content":content}}]})
                }.to_string();
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
            }
        });
        let cfg = ProbeCfg { prompt: "Reply OK".into(), tool_prompt: "Call run".into(), tool_name: "run".into(), max_tokens: 8, concurrency: 1, timeout_s: 5.0 };
        let steps = Mutex::new(Vec::new());
        let found = probe_all_live(&base, None, &cfg, &[daimo_tool()], &|p| steps.lock().unwrap().push(p.clone())).unwrap();
        assert_eq!(found.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["a"]);
        let steps = steps.into_inner().unwrap();
        assert_eq!(steps[0], Probe::Listed(vec!["a".into(), "b".into()]), "the whole list first");
        assert!(matches!(&steps[1], Probe::Done(id, Some(p)) if id == "a" && !p.tools));
        assert_eq!(steps[2], Probe::Done("b".into(), None));
    }

    #[tokio::test]
    async fn a_fragmented_tool_call_round_trips_before_the_last_answer() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut first = listener.accept().unwrap().0;
            let request = exchange(&mut first, &[
                json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"read_file","arguments":"{\"path\":"}}]}}]}),
                json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"demo.rs\"}"}}]}}]}),
                json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}]}),
            ]);
            assert_eq!(request["tools"][0]["function"]["name"], "read_file");
            let mut second = listener.accept().unwrap().0;
            let request = exchange(&mut second, &[json!({"choices":[{"delta":{"content":"I found the setting."},"finish_reason":"stop"}]})]);
            let messages = request["messages"].as_array().unwrap();
            assert_eq!(messages[2]["tool_calls"][0]["id"], "call_1");
            assert_eq!(messages[3]["tool_call_id"], "call_1");
            assert_eq!(serde_json::from_str::<Value>(messages[3]["content"].as_str().unwrap()).unwrap(), json!({"line": 7}));
        });
        let state = tempfile::tempdir().unwrap();
        let tools = ApiTools::new(vec![json!({"type":"function","function":{"name":"read_file","parameters":{"type":"object"}}})], |name, args, _| {
            assert_eq!((name, args["path"].as_str()), ("read_file", Some("demo.rs")));
            json!({"line": 7})
        });
        let cfg = ApiCfg { base_url: url, model: "dummy".into(), key: None, max_history: 1, system: "system".into(), tool_rounds: 16, research: ResearchLimits::default() };
        let (api, mut events) = Api::start_with_tools(cfg, state.path(), None, Some(tools)).unwrap();
        api.send("Find a setting").await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(8), async {
            let mut delivered = String::new();
            while let Some(event) = events.recv().await {
                match event {
                    Ev::Text(text) => delivered.push_str(&text),
                    Ev::TurnDone { error } => {
                        assert!(error.is_none(), "{error:?}");
                        assert_eq!(delivered, "I found the setting.");
                        return;
                    }
                    _ => {}
                }
            }
            panic!("TurnDone was missing");
        }).await.unwrap();
        server.join().unwrap();
    }

    /// The reasoning of a thinking model is split from its words wherever a tag falls in the stream: `<think>` and
    /// `<thought>` blocks, even cut across pieces, are reasoning, the rest is the answer.
    #[test]
    fn a_think_tag_cut_across_pieces_still_splits_reasoning_from_the_answer() {
        let mut t = Thought::default();
        let mut got: Vec<(bool, String)> = Vec::new();
        for piece in ["<thi", "nk>weigh", " it</th", "ink>Ответ: ", "да.<", "thought>x</thought> Всё."] {
            got.extend(t.feed(piece));
        }
        got.extend(t.flush());
        let join = |thinking: bool| got.iter().filter(|(k, _)| *k == thinking).map(|(_, x)| x.as_str()).collect::<String>();
        assert_eq!(join(true), "weigh itx");
        assert_eq!(join(false), "Ответ: да. Всё.");
        let mut plain = Thought::default();
        let mut words: Vec<(bool, String)> = plain.feed("a < b and c <d");
        words.extend(plain.flush());
        assert_eq!(words.iter().map(|(_, x)| x.as_str()).collect::<String>(), "a < b and c <d", "a lone < is words");
        assert!(words.iter().all(|(k, _)| !k));
    }

    /// Gemma 4 over Gemini's OpenAI-compatible endpoint (tester t-858dd2be, gemma-4-26b-a4b-it): the reply began
    /// «<thought The user wants me to …», a tag without its `>`. Google's prompt formatting of Gemma 4 names the
    /// channel `<|channel>thought … <channel|>`. Each opening is reasoning up to `</thought>` or `<channel|>`, cut
    /// anywhere across pieces. With no closing at all the reasoning runs to the end of the stream.
    #[test]
    fn gemmas_thought_without_its_bracket_or_as_a_channel_is_reasoning() {
        let split = |pieces: &[&str]| {
            let mut t = Thought::default();
            let mut got: Vec<(bool, String)> = pieces.iter().flat_map(|p| t.feed(p)).collect();
            got.extend(t.flush());
            let join = |thinking: bool| got.iter().filter(|(k, _)| *k == thinking).map(|(_, x)| x.as_str()).collect::<String>();
            (join(true), join(false))
        };
        assert_eq!(split(&["<thou", "ght The user wants me to ", "try run.</thou", "ght>Запускаю."]),
            ("The user wants me to try run.".into(), "Запускаю.".into()));
        assert_eq!(split(&["<|chan", "nel>thought\nThe user greets.", "<chan", "nel|>Привет."]),
            ("\nThe user greets.".into(), "Привет.".into()));
        assert_eq!(split(&["<thought The user got a Command error .", " I should retry."]),
            ("The user got a Command error . I should retry.".into(), String::new()), "no closing: all of it is reasoning");
        assert_eq!(split(&["<thought>x", "<channel|>Да."]), ("x".into(), "Да.".into()));
        assert_eq!(split(&["I thought about it, <thoughtful> words."]), (String::new(), "I thought about it, <thoughtful> words.".into()),
            "a word that only starts like the tag is words");
    }

    /// A fake stream of a thinking model: `reasoning_content` (OpenAI-compatible servers), `<think>` in the content
    /// (Qwen, DeepSeek through a plain server) and a thought part of Gemini go out as Ev::Thinking and never as text;
    /// only the answer is text, kept in the history as the assistant's words, and the reasoning is not sent back.
    #[tokio::test]
    async fn the_reasoning_of_a_thinking_model_is_never_text_and_never_sent_back() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut first, _) = listener.accept().unwrap();
            exchange(&mut first, &[
                json!({"choices":[{"delta":{"reasoning_content":"The user greets. "}}]}),
                json!({"choices":[{"delta":{"content":"<think>Answer in Russian.</think>"}}]}),
                json!({"choices":[{"delta":{"content":"Gemini thinks here.","extra_content":{"google":{"thought":true}}}}]}),
                json!({"choices":[{"delta":{"content":"Привет!"},"finish_reason":"stop"}]}),
            ]);
            let (mut second, _) = listener.accept().unwrap();
            let request = exchange(&mut second, &[json!({"choices":[{"delta":{"content":"Ещё раз."},"finish_reason":"stop"}]})]);
            let messages = request["messages"].as_array().unwrap().clone();
            assert_eq!(messages[2], json!({"role":"assistant","content":"Привет!"}), "only the words go back: {messages:?}");
        });
        let state = tempfile::tempdir().unwrap();
        let cfg = ApiCfg { base_url: url, model: "thinker".into(), key: None, max_history: 8, system: "system".into(), tool_rounds: 1, research: ResearchLimits::default() };
        let (api, mut events) = Api::start(cfg, state.path(), None).unwrap();
        async fn turn(events: &mut mpsc::UnboundedReceiver<Ev>) -> (String, String) {
            let (mut text, mut thinking) = (String::new(), String::new());
            tokio::time::timeout(std::time::Duration::from_secs(8), async {
                while let Some(event) = events.recv().await {
                    match event {
                        Ev::Text(t) => text.push_str(&t),
                        Ev::Thinking(t) => thinking.push_str(&t),
                        Ev::TurnDone { error } => {
                            assert!(error.is_none(), "{error:?}");
                            return;
                        }
                        _ => {}
                    }
                }
                panic!("TurnDone was missing");
            }).await.unwrap();
            (text, thinking)
        }
        api.send("Привет").await.unwrap();
        let (text, thinking) = turn(&mut events).await;
        assert_eq!(text, "Привет!");
        assert_eq!(thinking, "The user greets. Answer in Russian.Gemini thinks here.");
        let kept: Value = serde_json::from_str(&std::fs::read_to_string(state.path().join(std::fs::read_dir(state.path()).unwrap().next().unwrap().unwrap().file_name())).unwrap()).unwrap();
        assert_eq!(kept[1]["content"], "Привет!");
        assert_eq!(kept[1]["reasoning"], "The user greets. Answer in Russian.Gemini thinks here.", "the chat shows it later");
        api.send("И что?").await.unwrap();
        let (text, thinking) = turn(&mut events).await;
        assert_eq!((text.as_str(), thinking.as_str()), ("Ещё раз.", ""));
        server.join().unwrap();
    }
}
