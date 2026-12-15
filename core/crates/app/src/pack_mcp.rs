//! Stdio MCP for tool-capable own models. Provider-managed sign-ins stay with their providers.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use brain::api::ApiTools;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::sync::Mutex;

use crate::config::Config;

const MAX_FRAME: u64 = 1024 * 1024;

#[derive(Deserialize)]
struct StdioConfig {
    command: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default = "startup_timeout")]
    startup_timeout_s: u64,
    #[serde(default = "tool_timeout")]
    tool_timeout_s: u64,
}

fn startup_timeout() -> u64 { 10 }
fn tool_timeout() -> u64 { 60 }

struct Client {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next_id: u64,
}

impl Client {
    fn spawn(config: &StdioConfig, cwd: &Path) -> std::io::Result<Self> {
        let mut child = spawn::tokio_command(&config.command)
            .args(&config.args).envs(&config.env).current_dir(cwd)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
            .kill_on_drop(true).spawn()?;
        let input = child.stdin.take().expect("piped");
        let output = BufReader::new(child.stdout.take().expect("piped"));
        Ok(Self { child, input, output, next_id: 0 })
    }

    async fn write(&mut self, message: Value) -> Result<(), String> {
        self.input.write_all(format!("{message}\n").as_bytes()).await.map_err(|e| e.to_string())
    }

    async fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        self.write(json!({"jsonrpc":"2.0", "id":id, "method":method, "params":params})).await?;
        loop {
            let mut frame = Vec::new();
            let n = (&mut self.output).take(MAX_FRAME + 1).read_until(b'\n', &mut frame).await.map_err(|e| e.to_string())?;
            if n == 0 || n as u64 > MAX_FRAME {
                return Err(format!("{method}: missing or oversized MCP response"));
            }
            let response: Value = serde_json::from_slice(&frame).map_err(|e| format!("{method}: invalid MCP response: {e}"))?;
            if let (Some(request_id), Some(method)) = (response.get("id"), response["method"].as_str()) {
                let reply = if method == "ping" {
                    json!({"jsonrpc":"2.0", "id":request_id, "result":{}})
                } else {
                    json!({"jsonrpc":"2.0", "id":request_id, "error":{"code":-32601,"message":"Method not supported"}})
                };
                self.write(reply).await?;
            } else if response["id"] == id {
                return response.get("result").cloned().ok_or_else(|| {
                    format!("{method}: MCP error {}", response["error"]["code"])
                });
            }
        }
    }

    async fn list(&mut self) -> Result<Vec<Value>, String> {
        let info = self.request("initialize", json!({"protocolVersion":"2025-11-25", "capabilities":{},
            "clientInfo":{"name":"Daimo", "version":env!("CARGO_PKG_VERSION")}})).await?;
        if !matches!(info["protocolVersion"].as_str(), Some("2025-11-25" | "2025-06-18" | "2025-03-26" | "2024-11-05")) {
            return Err("unsupported MCP protocol version".into());
        }
        self.write(json!({"jsonrpc":"2.0", "method":"notifications/initialized"})).await?;
        let mut tools = Vec::new();
        let mut seen = BTreeSet::new();
        let mut params = json!({});
        loop {
            let page = self.request("tools/list", params).await?;
            tools.extend(page["tools"].as_array().ok_or("MCP tools/list has no tools array")?.iter().cloned());
            let Some(cursor) = page["nextCursor"].as_str() else { return Ok(tools) };
            if !seen.insert(cursor.to_owned()) { return Err("repeated MCP tools cursor".into()); }
            params = json!({"cursor":cursor});
        }
    }
}

struct Tool {
    client: Arc<Mutex<Client>>,
    timeout: Duration,
    name: String,
}

async fn cancelled(stop: &AtomicBool) {
    while !stop.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

impl Tool {
    async fn run(&self, args: Value, stop: &AtomicBool) -> Result<Value, String> {
        let mut client = tokio::select! {
            biased;
            _ = cancelled(stop) => return Err("cancelled".into()),
            client = self.client.lock() => client,
        };
        let result = tokio::select! {
            biased;
            _ = cancelled(stop) => Err("cancelled".into()),
            reply = tokio::time::timeout(self.timeout, client.request("tools/call", json!({"name":self.name,"arguments":args}))) => {
                reply.unwrap_or_else(|_| Err("MCP tool call timed out".into()))
            }
        };
        if result.is_err() && stop.load(Ordering::SeqCst) {
            let _ = client.child.start_kill();
        }
        result
    }
}

async fn discover(raw: Value, cwd: &Path) -> Result<(Arc<Mutex<Client>>, Duration, Vec<Value>), String> {
    let cfg: StdioConfig = serde_json::from_value(raw).map_err(|e| e.to_string())?;
    let mut client = Client::spawn(&cfg, cwd).map_err(|e| e.to_string())?;
    let tools = tokio::time::timeout(Duration::from_secs(cfg.startup_timeout_s), client.list())
        .await.map_err(|_| "MCP startup timed out".to_string())??;
    Ok((Arc::new(Mutex::new(client)), Duration::from_secs(cfg.tool_timeout_s), tools))
}

pub async fn with_packs(base: ApiTools, cfg: &Config, active_auto: &BTreeSet<String>, cwd: &Path) -> ApiTools {
    let mut discoveries = tokio::task::JoinSet::new();
    for (key, pack) in &cfg.packs {
        if cfg.pack_active(key, active_auto) && pack.supports("api") {
            let (key, raw, cwd) = (key.clone(), pack.mcp.clone().expect("stdio binding"), cwd.to_path_buf());
            discoveries.spawn(async move { (key, discover(raw, &cwd).await) });
        }
    }
    let mut schemas = base.definitions().to_vec();
    let mut tools = BTreeMap::new();
    let mut discovered = BTreeMap::new();
    while let Some(Ok((key, result))) = discoveries.join_next().await {
        discovered.insert(key, result);
    }
    for (key, result) in discovered {
        let (client, timeout, listed) = match result {
            Ok(connected) => connected,
            Err(e) => {
                crate::log::say_log("pack", &format!("{key}: {e}"));
                continue;
            }
        };
        for entry in listed {
            let Some(name) = entry["name"].as_str() else { continue };
            if !entry["inputSchema"].is_object() { continue; }
            let alias: String = format!("mcp__{key}__{name}").chars().map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') { c } else { '_' }
            }).collect();
            if alias.len() > 64 || tools.contains_key(&alias) { continue; }
            schemas.push(json!({"type":"function","function":{"name":alias,
                "description":entry["description"].as_str().unwrap_or(name),"parameters":entry["inputSchema"]}}));
            tools.insert(alias, Tool { client: client.clone(), timeout, name: name.into() });
        }
    }
    let runtime = tokio::runtime::Handle::current();
    ApiTools::new(schemas, move |name, args, stop| {
        let Some(tool) = tools.get(name) else { return base.run(name, args, stop); };
        // API tool handlers execute on the API transport's blocking worker.
        runtime.block_on(tool.run(args, stop)).unwrap_or_else(|e| json!({"ok":false,"error":e}))
    })
}
