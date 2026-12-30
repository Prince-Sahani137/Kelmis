use crate::db::{McpServer, McpTool};
use crate::security::{redact_secrets, validate_mcp_url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;
use rusqlite::params;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McpCurated {
    pub id: String,
    pub name: String,
    pub description: String,
    pub url: String,
    pub publisher: String,
    pub version: String,
    pub auth: String,
    pub token_hint: String,
    pub category: String,
}

#[allow(clippy::too_many_arguments)]
fn curated(id: &str, name: &str, description: &str, url: &str, publisher: &str, auth: &str, token_hint: &str, category: &str) -> McpCurated {
    McpCurated {
        id: id.into(), name: name.into(), description: description.into(), url: url.into(),
        publisher: publisher.into(), version: "remote".into(), auth: auth.into(),
        token_hint: token_hint.into(), category: category.into(),
    }
}

/// Curated remote MCP servers. All Streamable HTTP, all remote — Kelmis only launches local STDIO servers that you explicitly configure,
/// which keeps the "one-tap install" story from turning into "one-tap arbitrary code execution".
pub fn curated_servers() -> Vec<McpCurated> {
    // Remote Streamable HTTP / SSE endpoints. Keep this list to hosted servers so one-click install
    // never downloads or runs code; local runners go through the Custom STDIO tab.
    vec![
        curated("context7", "Context7", "Up-to-date library documentation and code examples for thousands of packages.", "https://mcp.context7.com/mcp", "Upstash", "optional", "Context7 API key (optional, raises rate limits)", "Documentation"),
        curated("deepwiki", "DeepWiki", "Ask questions about any public GitHub repository and get cited answers.", "https://mcp.deepwiki.com/mcp", "Cognition", "none", "", "Code"),
        curated("microsoft-learn", "Microsoft Learn", "Search official Microsoft, Azure and .NET documentation.", "https://learn.microsoft.com/api/mcp", "Microsoft", "none", "", "Documentation"),
        curated("cloudflare-docs", "Cloudflare Docs", "Search Cloudflare developer documentation for Workers, Pages and more.", "https://docs.mcp.cloudflare.com/mcp", "Cloudflare", "none", "", "Documentation"),
        curated("huggingface", "Hugging Face", "Search models, datasets and Spaces on the Hugging Face Hub.", "https://huggingface.co/mcp", "Hugging Face", "optional", "Hugging Face access token (optional)", "AI"),
        curated("exa", "Exa Search", "Neural web search and page reading for research and current information.", "https://mcp.exa.ai/mcp", "Exa", "optional", "Exa API key (optional, raises limits)", "AI"),
        curated("firecrawl", "Firecrawl", "Scrape, crawl and search the web, returning clean markdown for the model.", "https://mcp.firecrawl.dev/v1/mcp", "Firecrawl", "required", "Firecrawl API key", "AI"),
        curated("apify", "Apify", "Run thousands of ready-made web scraping and automation actors.", "https://mcp.apify.com", "Apify", "required", "Apify API token", "Automation"),
        curated("browserbase", "Browserbase", "Cloud browser sessions for navigating and inspecting live pages.", "https://mcp.browserbase.com/mcp", "Browserbase", "required", "Browserbase API key", "AI"),
        curated("github", "GitHub", "Issues, pull requests, repositories and code search from GitHub.", "https://api.githubcopilot.com/mcp/", "GitHub", "required", "GitHub fine-grained PAT with repository access", "Code"),
        curated("postman", "Postman", "Search API collections, workspaces and run API tests.", "https://mcp.postman.com/mcp", "Postman", "required", "Postman API key", "Developer"),
        curated("linear", "Linear", "Search and manage issues, projects and cycles in Linear.", "https://mcp.linear.app/mcp", "Linear", "required", "Linear API key or OAuth access token", "Productivity"),
        curated("notion", "Notion", "Search and read pages and databases in your Notion workspace.", "https://mcp.notion.com/mcp", "Notion", "required", "Notion integration token or OAuth access token", "Productivity"),
        curated("atlassian", "Atlassian", "Jira issues and Confluence pages for your team workspace.", "https://mcp.atlassian.com/v1/mcp", "Atlassian", "required", "Atlassian API token or OAuth access token", "Productivity"),
        curated("asana", "Asana", "Search and update projects, tasks and assignments in Asana.", "https://mcp.asana.com/v2/mcp", "Asana", "required", "Asana access token", "Productivity"),
        curated("intercom", "Intercom", "Look up customer conversations and help desk articles.", "https://mcp.intercom.com/mcp", "Intercom", "required", "Intercom access token", "Support"),
        curated("sentry", "Sentry", "Inspect errors, issues and traces from your Sentry projects.", "https://mcp.sentry.dev/mcp", "Sentry", "required", "Sentry OAuth access token", "Observability"),
        curated("grafana", "Grafana", "Query dashboards, alerts and observability data from Grafana.", "https://mcp.grafana.com/mcp", "Grafana", "required", "Grafana service account token", "Observability"),
        curated("honeycomb", "Honeycomb", "Investigate traces, logs and service health in Honeycomb.", "https://mcp.honeycomb.io/mcp", "Honeycomb", "required", "Honeycomb API key", "Observability"),
        curated("buildkite", "Buildkite", "Inspect pipelines, builds and CI failures from Buildkite.", "https://mcp.buildkite.com/mcp", "Buildkite", "required", "Buildkite API token", "CI/CD"),
        curated("vercel", "Vercel", "Manage projects, deployments and logs on Vercel.", "https://mcp.vercel.com", "Vercel", "required", "Vercel access token", "Infrastructure"),
        curated("netlify", "Netlify", "Inspect sites, deploys and build logs on Netlify.", "https://mcp.netlify.com/mcp", "Netlify", "required", "Netlify personal access token", "Infrastructure"),
        curated("supabase", "Supabase", "Query projects, tables and logs in your Supabase account.", "https://mcp.supabase.com/mcp", "Supabase", "required", "Supabase personal access token", "Database"),
        curated("neon", "Neon", "Manage Neon Postgres projects, branches and SQL queries.", "https://mcp.neon.tech/mcp", "Neon", "required", "Neon API key", "Database"),
        curated("airtable", "Airtable", "Search and update records across Airtable bases.", "https://mcp.airtable.com/mcp", "Airtable", "required", "Airtable personal access token", "Database"),
        curated("stripe", "Stripe", "Explore Stripe documentation and account data.", "https://mcp.stripe.com", "Stripe", "required", "Stripe API key or OAuth access token", "Payments"),
        curated("paypal", "PayPal", "Inspect transactions, invoices and payments in PayPal.", "https://mcp.paypal.com/mcp", "PayPal", "required", "PayPal OAuth access token", "Payments"),
        curated("plaid", "Plaid", "Check financial data connections and account health in Plaid.", "https://api.dashboard.plaid.com/mcp/sse", "Plaid", "required", "Plaid API keys or OAuth access token", "Payments"),
        curated("figma", "Figma", "Read design files, frames and components from Figma.", "https://mcp.figma.com/mcp", "Figma", "required", "Figma personal access token", "Design"),
        curated("canva", "Canva", "Search, create and update designs in Canva.", "https://mcp.canva.com/mcp", "Canva", "required", "Canva access token", "Design"),
        curated("dropbox", "Dropbox", "Search and read files in your Dropbox account.", "https://mcp.dropbox.com/mcp", "Dropbox", "required", "Dropbox access token", "Storage"),
        curated("box", "Box", "Search and read files and folders in Box.", "https://mcp.box.com/mcp", "Box", "required", "Box access token", "Storage"),
    ]
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McpServerInfo {
    pub server: McpServer,
    pub tools: Vec<McpTool>,
    pub has_token: bool,
    pub curated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McpApplyResult {
    pub path: String,
    pub servers: Vec<String>,
    pub backup: Option<String>,
}

pub struct McpClient {
    url: String,
    token: String,
    client: reqwest::Client,
    session_id: Option<String>,
    next_id: u64,
}

impl McpClient {
    pub fn new(url: &str, token: &str) -> Result<Self, String> {
        let url = validate_mcp_url(url)?;
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(45))
            .user_agent("Kelmis/0.1 (Linux desktop)")
            .build()
            .map_err(|e| format!("Could not create HTTP client: {e}"))?;
        Ok(Self { url, token: token.trim().to_string(), client, session_id: None, next_id: 1 })
    }

    fn headers(&self) -> Vec<(&'static str, String)> {
        let mut h = vec![
            ("Content-Type", "application/json".to_string()),
            ("Accept", "application/json, text/event-stream".to_string()),
            ("MCP-Protocol-Version", "2025-03-26".to_string()),
        ];
        if !self.token.is_empty() {
            h.push(("Authorization", format!("Bearer {}", self.token)));
        }
        if let Some(sid) = &self.session_id {
            h.push(("Mcp-Session-Id", sid.clone()));
        }
        h
    }

    async fn post(&mut self, payload: Value, expect_response: bool) -> Result<Option<Value>, String> {
        let mut req = self.client.post(&self.url);
        for (k, v) in self.headers() {
            req = req.header(k, v);
        }
        let resp = req.json(&payload).send().await.map_err(|e| format!("Could not reach MCP server: {}", redact_secrets(&e.to_string())))?;
        if let Some(sid) = resp.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()) {
            if !sid.is_empty() {
                self.session_id = Some(sid.to_string());
            }
        }
        let status = resp.status();
        let content_type = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            let clean = redact_secrets(body.trim());
            let short: String = clean.chars().take(500).collect();
            return Err(if short.is_empty() { format!("MCP server returned HTTP {}", status.as_u16()) } else { format!("MCP server returned HTTP {}: {}", status.as_u16(), short) });
        }
        if !expect_response || status.as_u16() == 202 || status.as_u16() == 204 || body.trim().is_empty() {
            return Ok(None);
        }
        // Streamable HTTP servers answer with plain JSON or an SSE stream. We don't implement the whole SSE spec,
        // just enough to pull out the JSON-RPC messages (see parse_sse_messages).
        let messages: Vec<Value> = if content_type.contains("text/event-stream") {
            parse_sse_messages(&body)
        } else {
            match serde_json::from_str::<Value>(&body) {
                Ok(v) => vec![v],
                Err(_) => return Err("MCP server returned an unexpected response.".into()),
            }
        };
        let wanted_id = payload.get("id").cloned();
        let mut fallback: Option<Value> = None;
        for msg in messages {
            if msg.get("id").is_some() && msg.get("id") == wanted_id.as_ref() {
                return rpc_result(msg).map(Some);
            }
            if msg.get("result").is_some() || msg.get("error").is_some() {
                fallback = Some(msg);
            }
        }
        match fallback {
            Some(msg) => rpc_result(msg).map(Some),
            None => Err("MCP server did not return a JSON-RPC response.".into()),
        }
    }

    pub async fn initialize(&mut self) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": {"name": "kelmis", "version": "0.1.0"}
            }
        });
        let result = self.post(payload, true).await?.ok_or_else(|| "MCP server returned an empty initialize response.".to_string())?;
        // The initialized notification has no id and expects no response body.
        let _ = self.post(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}), false).await;
        Ok(result)
    }

    pub async fn list_tools(&mut self) -> Result<Vec<McpTool>, String> {
        let mut tools: Vec<McpTool> = Vec::new();
        let mut cursor: Option<String> = None;
        // Follow nextCursor for up to 10 pages. A server with more than 500 tools is a cry for help.
        for _ in 0..10 {
            let id = self.next_id;
            self.next_id += 1;
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let result = self.post(json!({"jsonrpc": "2.0", "id": id, "method": "tools/list", "params": params}), true).await?
                .ok_or_else(|| "MCP server returned an empty tools/list response.".to_string())?;
            if let Some(arr) = result.get("tools").and_then(|t| t.as_array()) {
                for t in arr {
                    let name = t.get("name").and_then(|n| n.as_str()).unwrap_or("");
                    if name.is_empty() { continue; }
                    let description = t.get("description").and_then(|d| d.as_str()).unwrap_or("");
                    let schema = t.get("inputSchema").cloned().unwrap_or_else(|| json!({})).to_string();
                    let read_only = t.pointer("/annotations/readOnlyHint").and_then(|b| b.as_bool()).unwrap_or(false);
                    tools.push(McpTool { server_id: String::new(), name: name.to_string(), description: description.to_string(), schema, read_only, allowed: false });
                    if tools.len() >= 500 { break; }
                }
            }
            cursor = result.get("nextCursor").and_then(|c| c.as_str()).filter(|c| !c.is_empty()).map(|c| c.to_string());
            if cursor.is_none() { break; }
        }
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        tools.dedup_by(|a, b| a.name == b.name);
        Ok(tools)
    }

    pub async fn call_tool(&mut self, name: &str, arguments: Value) -> Result<String, String> {
        let id = self.next_id;
        self.next_id += 1;
        let result = self.post(json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}}), true).await?
            .ok_or_else(|| "MCP server returned an empty tools/call response.".to_string())?;
        flatten_tool_result(&result)
    }
}

/// Flattens MCP content blocks into plain text. Shared by HTTP and STDIO transports.
fn flatten_tool_result(result: &Value) -> Result<String, String> {
    let is_error = result.get("isError").and_then(|b| b.as_bool()).unwrap_or(false);
    let mut parts: Vec<String> = Vec::new();
    if let Some(content) = result.get("content").and_then(|c| c.as_array()) {
        for item in content {
            match item.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                "text" => {
                    if let Some(t) = item.get("text").and_then(|t| t.as_str()) { parts.push(t.to_string()); }
                }
                "image" => parts.push(format!("[image: {}]", item.get("mimeType").and_then(|m| m.as_str()).unwrap_or("image"))),
                "resource" => {
                    let text = item.pointer("/resource/text").and_then(|t| t.as_str()).map(|s| s.to_string())
                        .or_else(|| item.pointer("/resource/uri").and_then(|u| u.as_str()).map(|s| s.to_string()))
                        .unwrap_or_else(|| "[resource]".into());
                    parts.push(text);
                }
                "resource_link" => parts.push(item.get("uri").and_then(|u| u.as_str()).unwrap_or("[resource link]").to_string()),
                _ => parts.push(item.to_string()),
            }
        }
    }
    if parts.is_empty() {
        if let Some(structured) = result.get("structuredContent") {
            parts.push(structured.to_string());
        }
    }
    let text: String = parts.join("\n").chars().take(24_000).collect();
    if is_error {
        return Err(if text.is_empty() { "The MCP tool reported an error.".into() } else { text });
    }
    Ok(if text.is_empty() { "(empty result)".into() } else { text })
}

fn rpc_result(msg: Value) -> Result<Value, String> {
    if let Some(err) = msg.get("error") {
        let code = err.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
        let message = err.get("message").and_then(|m| m.as_str()).unwrap_or("Unknown MCP error");
        return Err(format!("MCP error {code}: {}", redact_secrets(message)));
    }
    Ok(msg.get("result").cloned().unwrap_or(Value::Null))
}

/// Pulls JSON-RPC messages out of an SSE body. Multi-line `data:` events get joined with newlines, per the SSE spec.
/// Yes, I read the spec. No, I don't want to talk about it.
pub fn parse_sse_messages(body: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut data_lines: Vec<String> = Vec::new();
    let mut flush = |lines: &mut Vec<String>| {
        if lines.is_empty() { return; }
        let joined = lines.join("\n");
        lines.clear();
        if let Ok(v) = serde_json::from_str::<Value>(&joined) {
            out.push(v);
        }
    };
    for raw in body.lines() {
        let line = raw.trim_end_matches('\r');
        if line.is_empty() {
            flush(&mut data_lines);
        } else if let Some(rest) = line.strip_prefix("data:") {
            data_lines.push(rest.trim_start().to_string());
        }
    }
    flush(&mut data_lines);
    out
}

/// Connects, initializes and lists tools. Returns the tools with [server_id] filled in.
pub async fn connect_and_list(url: &str, token: &str, server_id: &str) -> Result<Vec<McpTool>, String> {
    let mut client = McpClient::new(url, token)?;
    client.initialize().await?;
    let mut tools = client.list_tools().await?;
    for t in &mut tools {
        t.server_id = server_id.to_string();
    }
    Ok(tools)
}

pub async fn call_remote_tool(url: &str, token: &str, name: &str, arguments: Value) -> Result<String, String> {
    let mut client = McpClient::new(url, token)?;
    client.initialize().await?;
    client.call_tool(name, arguments).await
}

/// Merges enabled Kelmis MCP servers into the user's OpenCode config, leaving their other settings alone.
/// Disabled Kelmis servers get removed from the `mcp` section. A backup is written before we touch anything,
/// and if the existing file isn't valid JSON we refuse to overwrite it (politely, but firmly).
pub fn apply_to_opencode(servers: &[(McpServer, Option<String>)]) -> Result<McpApplyResult, String> {
    let config_dir = std::env::var("XDG_CONFIG_HOME").ok().filter(|s| !s.trim().is_empty()).map(std::path::PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".config")))
        .ok_or_else(|| "Could not locate your config folder.".to_string())?;
    let dir = config_dir.join("opencode");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create OpenCode config folder: {e}"))?;
    let path = dir.join("opencode.json");
    let mut root: Value = if path.exists() {
        let raw = std::fs::read_to_string(&path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
        if raw.trim().is_empty() { json!({}) } else {
            serde_json::from_str(&raw).map_err(|_| format!("{} is not valid JSON; refusing to overwrite it.", path.display()))?
        }
    } else {
        json!({})
    };
    if !root.is_object() {
        return Err("OpenCode config root is not a JSON object; refusing to overwrite it.".into());
    }
    // Back up the existing config before merging. If the user hand-edited it, they get a way back.
    let mut backup: Option<String> = None;
    if path.exists() {
        let backup_path = dir.join("opencode.json.kelmis.bak");
        if std::fs::copy(&path, &backup_path).is_ok() {
            backup = Some(backup_path.to_string_lossy().to_string());
        }
    }
    let obj = root.as_object_mut().unwrap();
    if !obj.contains_key("$schema") {
        obj.insert("$schema".into(), json!("https://opencode.ai/config.json"));
    }
    let mcp = obj.entry("mcp").or_insert_with(|| json!({}));
    if !mcp.is_object() {
        return Err("The existing `mcp` value in OpenCode config is not an object; refusing to overwrite it.".into());
    }
    let mcp_obj = mcp.as_object_mut().unwrap();
    let mut applied: Vec<String> = Vec::new();
    for (server, token) in servers {
        if server.enabled {
            let mut entry = serde_json::Map::new();
            entry.insert("type".into(), json!("remote"));
            entry.insert("url".into(), json!(server.url));
            entry.insert("enabled".into(), json!(true));
            if let Some(t) = token.as_ref().filter(|t| !t.trim().is_empty()) {
                entry.insert("headers".into(), json!({"Authorization": format!("Bearer {}", t.trim())}));
            }
            mcp_obj.insert(server.id.clone(), Value::Object(entry));
            applied.push(server.id.clone());
        } else {
            mcp_obj.remove(&server.id);
        }
    }
    let pretty = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    // Temp file + rename, same trick as the editor save: no half-written config if the process dies mid-write.
    let tmp = dir.join("opencode.json.kelmis.tmp");
    std::fs::write(&tmp, pretty).map_err(|e| format!("Could not write OpenCode config: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("Could not save OpenCode config: {e}"))?;
    Ok(McpApplyResult { path: path.to_string_lossy().to_string(), servers: applied, backup })
}


// ---------------------------------------------------------------------------
// STDIO transport (local MCP server processes)
// ---------------------------------------------------------------------------

/// A local MCP server launched as a child process, speaking newline-delimited JSON-RPC over stdio.
/// The process is spawned directly (never through a shell), and killed when the client is dropped.
pub struct StdioClient {
    child: Child,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    next_id: u64,
}

impl StdioClient {
    pub async fn spawn(command: &str, args: &[String], env: &HashMap<String, String>) -> Result<Self, String> {
        let command = command.trim();
        if command.is_empty() {
            return Err("This STDIO MCP server has no command configured.".into());
        }
        let mut cmd = tokio::process::Command::new(command);
        cmd.args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        for (k, v) in env {
            cmd.env(k, v);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Could not start `{command}`: {}", redact_secrets(&e.to_string())))?;
        let stdin = child.stdin.take().ok_or_else(|| "MCP server has no stdin.".to_string())?;
        let stdout = child.stdout.take().ok_or_else(|| "MCP server has no stdout.".to_string())?;
        Ok(Self {
            child,
            stdin,
            lines: BufReader::new(stdout).lines(),
            next_id: 1,
        })
    }

    async fn send_line(&mut self, payload: &Value) -> Result<(), String> {
        let line = serde_json::to_string(payload).map_err(|e| e.to_string())?;
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| format!("Could not write to MCP server: {}", redact_secrets(&e.to_string())))?;
        self.stdin
            .write_all(b"\n")
            .await
            .map_err(|e| format!("Could not write to MCP server: {}", redact_secrets(&e.to_string())))?;
        self.stdin
            .flush()
            .await
            .map_err(|e| format!("Could not flush MCP server stdin: {}", redact_secrets(&e.to_string())))?;
        Ok(())
    }

    async fn request(&mut self, payload: Value) -> Result<Value, String> {
        let wanted_id = payload.get("id").cloned();
        self.send_line(&payload).await?;
        loop {
            let next = tokio::time::timeout(Duration::from_secs(30), self.lines.next_line())
                .await
                .map_err(|_| "MCP server did not respond in time.".to_string())?
                .map_err(|e| format!("Could not read from MCP server: {}", redact_secrets(&e.to_string())))?;
            let Some(raw) = next else {
                return Err("MCP server closed its output before responding.".into());
            };
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let msg: Value = match serde_json::from_str(trimmed) {
                Ok(v) => v,
                Err(_) => continue, // some servers print logs to stdout; skip non-JSON lines
            };
            if msg.get("id").is_some() && msg.get("id") == wanted_id.as_ref() {
                return rpc_result(msg);
            }
            // notifications and responses to earlier ids are ignored
        }
    }

    pub async fn initialize(&mut self) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let result = self
            .request(json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-03-26",
                    "capabilities": {},
                    "clientInfo": {"name": "kelmis", "version": "0.1.0"}
                }
            }))
            .await?;
        let _ = self
            .send_line(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
        Ok(result)
    }

    pub async fn list_tools(&mut self) -> Result<Vec<McpTool>, String> {
        let mut tools: Vec<McpTool> = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..10 {
            let id = self.next_id;
            self.next_id += 1;
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let result = self.request(json!({"jsonrpc": "2.0", "id": id, "method": "tools/list", "params": params})).await?;
            if let Some(arr) = result.get("tools").and_then(|t| t.as_array()) {
                for t in arr {
                    let name = t.get("name").and_then(|n| n.as_str()).unwrap_or("");
                    if name.is_empty() {
                        continue;
                    }
                    let description = t.get("description").and_then(|d| d.as_str()).unwrap_or("");
                    let schema = t.get("inputSchema").cloned().unwrap_or_else(|| json!({})).to_string();
                    let read_only = t.pointer("/annotations/readOnlyHint").and_then(|b| b.as_bool()).unwrap_or(false);
                    tools.push(McpTool { server_id: String::new(), name: name.to_string(), description: description.to_string(), schema, read_only, allowed: false });
                    if tools.len() >= 500 {
                        break;
                    }
                }
            }
            cursor = result.get("nextCursor").and_then(|c| c.as_str()).filter(|c| !c.is_empty()).map(|c| c.to_string());
            if cursor.is_none() {
                break;
            }
        }
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        tools.dedup_by(|a, b| a.name == b.name);
        Ok(tools)
    }

    pub async fn call_tool(&mut self, name: &str, arguments: Value) -> Result<String, String> {
        let id = self.next_id;
        self.next_id += 1;
        let result = self
            .request(json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}}))
            .await?;
        flatten_tool_result(&result)
    }

    pub fn shutdown(mut self) {
        let _ = self.child.start_kill();
    }
}

pub fn parse_args_json(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
}

/// Spawns a local MCP server, initializes it, lists its tools and shuts it down.
pub async fn connect_and_list_stdio(command: &str, args: &[String], env: &HashMap<String, String>, server_id: &str) -> Result<Vec<McpTool>, String> {
    let mut client = StdioClient::spawn(command, args, env).await?;
    client.initialize().await?;
    let mut tools = client.list_tools().await?;
    for t in &mut tools {
        t.server_id = server_id.to_string();
    }
    client.shutdown();
    Ok(tools)
}

/// Spawns a local MCP server, initializes it, calls one tool and shuts it down.
pub async fn call_stdio_tool(command: &str, args: &[String], env: &HashMap<String, String>, name: &str, arguments: Value) -> Result<String, String> {
    let mut client = StdioClient::spawn(command, args, env).await?;
    client.initialize().await?;
    let result = client.call_tool(name, arguments).await;
    client.shutdown();
    result
}

// ---------------------------------------------------------------------------
// Per-server / per-tool permissions and MCP audit history
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolPermission {
    pub server_id: String,
    pub tool_name: String,
    pub scope: String,
    pub scope_id: String,
    pub allowed: bool,
    pub requires_approval: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ServerPermission {
    pub server_id: String,
    pub scope: String,
    pub scope_id: String,
    pub allowed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McpAuditEntry {
    pub id: i64,
    pub ts: i64,
    pub server_id: String,
    pub tool_name: String,
    pub action: String,
    pub outcome: String,
    pub detail: String,
    pub duration_ms: i64,
}

/// Checks the most specific permission row for a tool call. Defaults to allowed when no rule exists.
pub fn tool_permission(db: &crate::db::Database, server_id: &str, tool_name: &str, scope: &str, scope_id: &str) -> (bool, bool) {
    let specific: Option<(i64, i64)> = db
        .query(|conn| {
            use rusqlite::OptionalExtension;
            conn.query_row(
                "SELECT allowed, requires_approval FROM mcp_tool_permissions WHERE server_id = ? AND tool_name = ? AND scope = ? AND scope_id = ?",
                params![server_id, tool_name, scope, scope_id],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
            )
            .optional()
        })
        .ok()
        .flatten();
    if let Some((allowed, approval)) = specific {
        return (allowed != 0, approval != 0);
    }
    let server_row: Option<i64> = db
        .query(|conn| {
            use rusqlite::OptionalExtension;
            conn.query_row(
                "SELECT allowed FROM mcp_server_permissions WHERE server_id = ? AND scope = ? AND scope_id = ?",
                params![server_id, scope, scope_id],
                |r| r.get(0),
            )
            .optional()
        })
        .ok()
        .flatten();
    match server_row {
        Some(a) => (a != 0, false),
        None => (true, false),
    }
}

pub fn set_tool_permission(db: &crate::db::Database, server_id: &str, tool_name: &str, scope: &str, scope_id: &str, allowed: bool, requires_approval: bool) -> Result<(), String> {
    db.query(|conn| {
        conn.execute(
            "INSERT INTO mcp_tool_permissions(server_id, tool_name, scope, scope_id, allowed, requires_approval) VALUES(?, ?, ?, ?, ?, ?)
             ON CONFLICT(server_id, tool_name, scope, scope_id) DO UPDATE SET allowed = excluded.allowed, requires_approval = excluded.requires_approval",
            params![server_id, tool_name, scope, scope_id, if allowed { 1 } else { 0 }, if requires_approval { 1 } else { 0 }],
        )?;
        Ok(())
    })?;
    Ok(())
}

pub fn set_server_permission(db: &crate::db::Database, server_id: &str, scope: &str, scope_id: &str, allowed: bool) -> Result<(), String> {
    db.query(|conn| {
        conn.execute(
            "INSERT INTO mcp_server_permissions(server_id, scope, scope_id, allowed) VALUES(?, ?, ?, ?)
             ON CONFLICT(server_id, scope, scope_id) DO UPDATE SET allowed = excluded.allowed",
            params![server_id, scope, scope_id, if allowed { 1 } else { 0 }],
        )?;
        Ok(())
    })?;
    Ok(())
}

pub fn list_tool_permissions(db: &crate::db::Database, server_id: Option<&str>) -> Vec<ToolPermission> {
    db.query(|conn| {
        let (sql, args): (String, Vec<String>) = match server_id.filter(|s| !s.trim().is_empty()) {
            Some(id) => (
                "SELECT server_id, tool_name, scope, scope_id, allowed, requires_approval FROM mcp_tool_permissions WHERE server_id = ? ORDER BY tool_name, scope".into(),
                vec![id.to_string()],
            ),
            None => (
                "SELECT server_id, tool_name, scope, scope_id, allowed, requires_approval FROM mcp_tool_permissions ORDER BY server_id, tool_name, scope".into(),
                vec![],
            ),
        };
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), |r| {
            Ok(ToolPermission {
                server_id: r.get(0)?,
                tool_name: r.get(1)?,
                scope: r.get(2)?,
                scope_id: r.get(3)?,
                allowed: r.get::<_, i64>(4)? != 0,
                requires_approval: r.get::<_, i64>(5)? != 0,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

pub fn list_server_permissions(db: &crate::db::Database) -> Vec<ServerPermission> {
    db.query(|conn| {
        let mut stmt = conn.prepare("SELECT server_id, scope, scope_id, allowed FROM mcp_server_permissions ORDER BY server_id, scope")?;
        let rows = stmt.query_map([], |r| {
            Ok(ServerPermission {
                server_id: r.get(0)?,
                scope: r.get(1)?,
                scope_id: r.get(2)?,
                allowed: r.get::<_, i64>(3)? != 0,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

pub fn log_audit(db: &crate::db::Database, server_id: &str, tool_name: &str, action: &str, outcome: &str, detail: &str, duration_ms: i64) {
    let clean: String = redact_secrets(detail).chars().take(1000).collect();
    let _ = db.query(|conn| {
        conn.execute(
            "INSERT INTO mcp_audit(ts, server_id, tool_name, action, outcome, detail, duration_ms) VALUES(?, ?, ?, ?, ?, ?, ?)",
            params![crate::security::now_ms(), server_id, tool_name, action, outcome, clean, duration_ms],
        )?;
        Ok(())
    });
}

pub fn list_audit(db: &crate::db::Database, server_id: Option<&str>, limit: i64) -> Vec<McpAuditEntry> {
    db.query(|conn| {
        let (sql, args): (String, Vec<String>) = match server_id.filter(|s| !s.trim().is_empty()) {
            Some(id) => (
                "SELECT id, ts, server_id, tool_name, action, outcome, detail, duration_ms FROM mcp_audit WHERE server_id = ? ORDER BY id DESC LIMIT ?".into(),
                vec![id.to_string(), limit.clamp(1, 500).to_string()],
            ),
            None => (
                "SELECT id, ts, server_id, tool_name, action, outcome, detail, duration_ms FROM mcp_audit ORDER BY id DESC LIMIT ?".into(),
                vec![limit.clamp(1, 500).to_string()],
            ),
        };
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), |r| {
            Ok(McpAuditEntry {
                id: r.get(0)?,
                ts: r.get(1)?,
                server_id: r.get(2)?,
                tool_name: r.get(3)?,
                action: r.get(4)?,
                outcome: r.get(5)?,
                detail: r.get(6)?,
                duration_ms: r.get(7)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}


#[cfg(test)]
mod permission_tests {
    use super::*;
    use crate::db::Database;

    #[test]
    fn permissions_default_allow_and_override_per_tool() {
        let db = Database::open_in_memory().unwrap();
        db.query(|conn| {
            conn.execute("INSERT INTO mcp_servers(id, name, description, source, url, transport, publisher, version, auth, enabled, status, created, updated) VALUES('s1', 'S', '', 'custom', '', 'stdio', 'x', '1', 'none', 1, 'connected', 1, 1)", [])?;
            Ok(())
        }).unwrap();
        assert_eq!(tool_permission(&db, "s1", "read", "application", ""), (true, false));
        set_tool_permission(&db, "s1", "write", "application", "", false, false).unwrap();
        assert_eq!(tool_permission(&db, "s1", "write", "application", ""), (false, false));
        set_tool_permission(&db, "s1", "write", "application", "", true, true).unwrap();
        assert_eq!(tool_permission(&db, "s1", "write", "application", ""), (true, true));
        set_server_permission(&db, "s1", "application", "", false).unwrap();
        assert_eq!(tool_permission(&db, "s1", "read", "application", ""), (false, false));
        assert_eq!(tool_permission(&db, "s1", "write", "application", ""), (true, true));
        assert_eq!(list_tool_permissions(&db, Some("s1")).len(), 1);
        assert_eq!(list_server_permissions(&db).len(), 1);
    }

    #[test]
    fn audit_is_recorded_and_redacts_secrets() {
        let db = Database::open_in_memory().unwrap();
        log_audit(&db, "s1", "search", "tool_call", "error", "failed with token=sk-secret123456", 42);
        let rows = list_audit(&db, Some("s1"), 10);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].outcome, "error");
        assert!(!rows[0].detail.contains("sk-secret123456"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn curated_list_is_valid_and_unique() {
        let list = curated_servers();
        assert!(list.len() >= 25);
        let mut ids: Vec<&str> = list.iter().map(|s| s.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), list.len());
        for s in &list {
            assert!(validate_mcp_url(&s.url).is_ok(), "bad url for {}", s.id);
            assert!(matches!(s.auth.as_str(), "none" | "optional" | "required"));
        }
    }

    #[test]
    fn parses_sse_messages() {
        let body = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"ok\":true}}\n\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\",\"params\":{}}\n\n";
        let msgs = parse_sse_messages(body);
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0]["result"]["ok"], true);
        assert!(parse_sse_messages("garbage").is_empty());
    }

    fn mock_mcp_server() -> (String, Arc<AtomicUsize>) {
        let server = tiny_http::Server::http(("127.0.0.1", 0)).unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        let count = Arc::new(AtomicUsize::new(0));
        let c2 = count.clone();
        std::thread::spawn(move || {
            for mut request in server.incoming_requests() {
                let mut body = String::new();
                let _ = request.as_reader().read_to_string(&mut body);
                let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let method = v.get("method").and_then(|m| m.as_str()).unwrap_or("");
                let id = v.get("id").cloned().unwrap_or(Value::Null);
                let auth_ok = request.headers().iter().any(|h| h.field.equiv("Authorization") && h.value.as_str() == "Bearer secret-token");
                let (status, content_type, response) = match method {
                    "initialize" => (200, "application/json", json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"mock","version":"1"}}}).to_string()),
                    "notifications/initialized" => (202, "application/json", String::new()),
                    "tools/list" => {
                        if !auth_ok {
                            (401, "application/json", "{\"error\":\"missing token\"}".to_string())
                        } else {
                            (200, "text/event-stream", format!("event: message\ndata: {}\n\n", json!({"jsonrpc":"2.0","id":id,"result":{"tools":[{"name":"echo","description":"Echo text","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true}},{"name":"add","description":"Add numbers","inputSchema":{"type":"object"}}]}})))
                        }
                    }
                    "tools/call" => {
                        let name = v.pointer("/params/name").and_then(|n| n.as_str()).unwrap_or("");
                        if name == "echo" {
                            let text = v.pointer("/params/arguments/text").and_then(|t| t.as_str()).unwrap_or("");
                            (200, "application/json", json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":format!("echo: {text}")}]}}).to_string())
                        } else {
                            (200, "application/json", json!({"jsonrpc":"2.0","id":id,"result":{"isError":true,"content":[{"type":"text","text":"unknown tool"}]}}).to_string())
                        }
                    }
                    _ => (200, "application/json", json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"method not found"}}).to_string()),
                };
                c2.fetch_add(1, Ordering::Relaxed);
                let mut resp = tiny_http::Response::from_string(response).with_status_code(status);
                resp = resp.with_header(tiny_http::Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes()).unwrap());
                if method == "initialize" {
                    resp = resp.with_header(tiny_http::Header::from_bytes(&b"Mcp-Session-Id"[..], &b"sess-123"[..]).unwrap());
                }
                let _ = request.respond(resp);
            }
        });
        (format!("http://127.0.0.1:{port}/mcp"), count)
    }

    #[tokio::test]
    async fn mcp_client_initializes_lists_and_calls_tools() {
        let (url, count) = mock_mcp_server();
        let tools = connect_and_list(&url, "secret-token", "mock").await.unwrap();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0].server_id, "mock");
        assert!(tools.iter().any(|t| t.name == "echo" && t.read_only));
        let result = call_remote_tool(&url, "secret-token", "echo", json!({"text": "hi"})).await.unwrap();
        assert_eq!(result, "echo: hi");
        let err = call_remote_tool(&url, "secret-token", "add", json!({})).await.unwrap_err();
        assert!(err.contains("unknown tool"));
        assert!(count.load(Ordering::Relaxed) >= 5);
    }

    #[tokio::test]
    async fn mcp_client_reports_auth_errors() {
        let (url, _) = mock_mcp_server();
        let err = connect_and_list(&url, "wrong-token", "mock").await.unwrap_err();
        assert!(err.contains("401"));
    }
}
