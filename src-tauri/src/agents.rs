use crate::db::{AgentRun, Database};
use crate::security::now_ms;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentHarness {
    OpenCode,
    Claude,
    Codex,
}

impl AgentHarness {
    pub fn id(self) -> &'static str {
        match self {
            AgentHarness::OpenCode => "opencode",
            AgentHarness::Claude => "claude",
            AgentHarness::Codex => "codex",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            AgentHarness::OpenCode => "OpenCode",
            AgentHarness::Claude => "Claude Code",
            AgentHarness::Codex => "Codex CLI",
        }
    }
    pub fn executable(self) -> &'static str {
        match self {
            AgentHarness::OpenCode => "opencode",
            AgentHarness::Claude => "claude",
            AgentHarness::Codex => "codex",
        }
    }
    pub fn model_hint(self) -> &'static str {
        match self {
            AgentHarness::OpenCode => "provider/model",
            AgentHarness::Claude => "alias or full model name",
            AgentHarness::Codex => "model name",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "opencode" => Some(AgentHarness::OpenCode),
            "claude" => Some(AgentHarness::Claude),
            "codex" => Some(AgentHarness::Codex),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HarnessInfo {
    pub id: String,
    pub label: String,
    pub executable: String,
    pub model_hint: String,
    pub found: bool,
    pub path: String,
    pub version: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AgentEventKind {
    Info,
    Thought,
    Read,
    Tool,
    Write,
    Command,
    Output,
    Error,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AgentEvent {
    pub kind: AgentEventKind,
    pub title: String,
    pub text: String,
    pub detail: String,
}

impl AgentEvent {
    fn new(kind: AgentEventKind, title: &str, text: &str, detail: &str) -> Self {
        Self { kind, title: title.to_string(), text: text.to_string(), detail: detail.to_string() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentRunRequest {
    pub harness: String,
    pub workspace: String,
    pub prompt: String,
    pub model: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentEventPayload {
    pub run_id: String,
    pub event: AgentEvent,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentDonePayload {
    pub run_id: String,
    pub status: String,
    pub exit_code: Option<i32>,
}

// Truncate long text so one giant stdout line can't nuke the event feed (or the SQLite row).
fn cap(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut s: String = text.chars().take(max).collect();
        s.push_str("\n… (truncated)");
        s
    }
}

fn content_text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|part| match part {
                Value::Object(o) => {
                    let t = o.get("text").and_then(|v| v.as_str()).or_else(|| o.get("content").and_then(|v| v.as_str())).unwrap_or("");
                    if t.is_empty() { None } else { Some(t.to_string()) }
                }
                Value::String(s) => Some(s.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Some(Value::Object(o)) => {
            let t = o.get("text").and_then(|v| v.as_str()).or_else(|| o.get("content").and_then(|v| v.as_str())).unwrap_or("");
            if t.is_empty() { Value::Object(o.clone()).to_string() } else { t.to_string() }
        }
        Some(other) => other.to_string(),
    }
}

/// Classifies a tool call by name and extracts a readable target/argument summary.
pub fn classify_tool_event(name: &str, input: &str) -> AgentEvent {
    let lower = name.to_lowercase();
    let parsed: Option<Value> = serde_json::from_str(input).ok();
    let field = |keys: &[&str]| -> Option<String> {
        let obj = parsed.as_ref()?.as_object()?;
        for k in keys {
            if let Some(v) = obj.get(*k) {
                if let Some(s) = v.as_str() {
                    if !s.trim().is_empty() {
                        return Some(s.to_string());
                    }
                }
            }
        }
        None
    };
    let detail = input.trim();
    let detail_opt = if detail.is_empty() || detail == "{}" { None } else { Some(detail.to_string()) };
    let target = field(&["file_path", "filePath", "path", "file", "pattern", "query", "command", "url", "prompt"])
        .or_else(|| detail_opt.as_ref().map(|d| cap(d, 1200)))
        .unwrap_or_default();
    let kind = if lower.starts_with("read")
        || matches!(lower.as_str(), "read" | "read_file" | "view" | "glob" | "grep" | "ls" | "list" | "list_dir" | "search" | "web_search" | "websearch" | "web_fetch" | "webfetch" | "fetch")
    {
        AgentEventKind::Read
    } else if lower.starts_with("write")
        || lower.starts_with("edit")
        || matches!(lower.as_str(), "write" | "write_file" | "edit" | "edit_file" | "multiedit" | "patch" | "apply_patch" | "notebookedit" | "create" | "delete" | "remove" | "rename" | "move")
    {
        AgentEventKind::Write
    } else if matches!(lower.as_str(), "bash" | "shell" | "terminal" | "exec" | "command" | "run" | "run_command" | "execute") {
        AgentEventKind::Command
    } else {
        AgentEventKind::Tool
    };
    let extra = detail_opt.filter(|d| *d != target).map(|d| cap(&d, 2000)).unwrap_or_default();
    AgentEvent { kind, title: name.to_string(), text: target, detail: extra }
}

/// Non-interactive args for each harness. Notice what's missing: no `--auto`, no permission-bypass flags.
/// Nivora never auto-approves anything for the agent — the CLI's own permission settings stay in charge,
/// and the UI makes the human click "run" first.
pub fn build_agent_args(harness: AgentHarness, model: &str) -> Vec<String> {
    let m = model.trim();
    match harness {
        AgentHarness::OpenCode => {
            let mut a: Vec<String> = vec!["run".into(), "--format".into(), "json".into(), "--thinking".into(), "--standalone".into()];
            if !m.is_empty() {
                a.push("--model".into());
                a.push(m.to_string());
            }
            a
        }
        AgentHarness::Claude => {
            let mut a: Vec<String> = vec!["-p".into(), "--output-format".into(), "stream-json".into(), "--verbose".into()];
            if !m.is_empty() {
                a.push("--model".into());
                a.push(m.to_string());
            }
            a
        }
        AgentHarness::Codex => {
            let mut a: Vec<String> = vec!["exec".into(), "--json".into()];
            if !m.is_empty() {
                a.push("--model".into());
                a.push(m.to_string());
            }
            a
        }
    }
}

pub fn agent_prompt_via_stdin(harness: AgentHarness) -> bool {
    // stdin for opencode too: its argv parsing lost the message, and a "-flag" prompt can't sneak in
    matches!(harness, AgentHarness::Claude | AgentHarness::OpenCode)
}

#[cfg(test)]
pub fn build_agent_command(harness: AgentHarness, executable: &str, prompt: &str, model: &str) -> Vec<String> {
    let mut cmd = vec![executable.to_string()];
    cmd.extend(build_agent_args(harness, model));
    if !agent_prompt_via_stdin(harness) {
        cmd.push("--".into());
        cmd.push(prompt.to_string());
    }
    cmd
}

fn parse_claude_event(v: &Value) -> Vec<AgentEvent> {
    let ty = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
    match ty {
        "assistant" => {
            let Some(content) = v.pointer("/message/content").and_then(|c| c.as_array()) else { return vec![] };
            let mut out = Vec::new();
            for block in content {
                match block.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                    "text" => {
                        if let Some(t) = block.get("text").and_then(|t| t.as_str()) {
                            if !t.is_empty() {
                                out.push(AgentEvent::new(AgentEventKind::Output, "", &cap(t, 12_000), ""));
                            }
                        }
                    }
                    "thinking" => {
                        let t = block.get("thinking").and_then(|t| t.as_str()).or_else(|| block.get("text").and_then(|t| t.as_str())).unwrap_or("");
                        if !t.is_empty() {
                            out.push(AgentEvent::new(AgentEventKind::Thought, "Thinking", &cap(t, 12_000), ""));
                        }
                    }
                    "redacted_thinking" => out.push(AgentEvent::new(AgentEventKind::Thought, "Thinking", "(redacted)", "")),
                    "tool_use" => {
                        let name = block.get("name").and_then(|n| n.as_str()).unwrap_or("tool");
                        let input = block.get("input").cloned().unwrap_or_else(|| json!({})).to_string();
                        out.push(classify_tool_event(name, &input));
                    }
                    _ => {}
                }
            }
            out
        }
        "user" => {
            let Some(content) = v.pointer("/message/content").and_then(|c| c.as_array()) else { return vec![] };
            let mut out = Vec::new();
            for block in content {
                if block.get("type").and_then(|t| t.as_str()) == Some("tool_result") {
                    let text = content_text(block.get("content"));
                    let is_error = block.get("is_error").and_then(|b| b.as_bool()).unwrap_or(false);
                    let text = if text.is_empty() { "(empty result)".to_string() } else { cap(&text, 4000) };
                    out.push(AgentEvent::new(
                        if is_error { AgentEventKind::Error } else { AgentEventKind::Tool },
                        if is_error { "Tool failed" } else { "Tool result" },
                        &text,
                        "",
                    ));
                }
            }
            out
        }
        "system" => {
            let sub = v.get("subtype").and_then(|s| s.as_str()).unwrap_or("");
            if sub == "init" {
                let model = v.get("model").and_then(|m| m.as_str()).unwrap_or("");
                vec![AgentEvent::new(AgentEventKind::Info, "Session started", model, "")]
            } else if sub == "error" || v.get("error").is_some() {
                let msg = v.get("error").and_then(|e| e.as_str()).map(|s| s.to_string()).unwrap_or_else(|| v.to_string());
                vec![AgentEvent::new(AgentEventKind::Error, "", &cap(&msg, 2000), "")]
            } else {
                vec![]
            }
        }
        "result" => {
            let is_error = v.get("is_error").and_then(|b| b.as_bool()).unwrap_or(false);
            let mut parts: Vec<String> = Vec::new();
            if let Some(turns) = v.get("num_turns").and_then(|n| n.as_i64()) {
                if turns > 0 {
                    parts.push(format!("{turns} turns"));
                }
            }
            if let Some(cost) = v.get("total_cost_usd").and_then(|c| c.as_f64()) {
                parts.push(format!("cost ${cost:.4}"));
            }
            let summary = parts.join(" · ");
            if is_error {
                let fallback = if summary.is_empty() { "The agent reported an error.".to_string() } else { summary.clone() };
                let msg = v.get("result").and_then(|r| r.as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string()).unwrap_or(fallback);
                vec![AgentEvent::new(AgentEventKind::Error, "Run failed", &cap(&msg, 4000), "")]
            } else if !summary.is_empty() {
                vec![AgentEvent::new(AgentEventKind::Info, "Finished", &summary, "")]
            } else {
                vec![]
            }
        }
        "error" => {
            let msg = v.get("error").and_then(|e| e.as_str()).or_else(|| v.get("message").and_then(|m| m.as_str())).unwrap_or("Agent error");
            vec![AgentEvent::new(AgentEventKind::Error, "", &cap(msg, 2000), "")]
        }
        _ => vec![],
    }
}

fn parse_codex_event(v: &Value) -> Vec<AgentEvent> {
    let ty = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
    if ty == "item.completed" || ty == "item.started" {
        let Some(item) = v.get("item") else { return vec![] };
        let started = ty == "item.started";
        let item_type = item.get("type").and_then(|t| t.as_str()).unwrap_or("");
        return match item_type {
            "agent_message" => {
                let text = item.get("text").and_then(|t| t.as_str()).unwrap_or("");
                if text.is_empty() { vec![] } else { vec![AgentEvent::new(AgentEventKind::Output, "", &cap(text, 12_000), "")] }
            }
            "reasoning" => {
                let text = item.get("text").and_then(|t| t.as_str()).map(|s| s.to_string()).unwrap_or_else(|| content_text(item.get("summary")));
                if text.trim().is_empty() { vec![] } else { vec![AgentEvent::new(AgentEventKind::Thought, "Thinking", &cap(&text, 12_000), "")] }
            }
            "command_execution" => {
                if started { return vec![]; }
                let command = item.get("command").and_then(|c| c.as_str()).unwrap_or("");
                let output = item.get("aggregated_output").and_then(|c| c.as_str()).unwrap_or("");
                let exit = item.get("exit_code").and_then(|c| c.as_i64());
                let status = item.get("status").and_then(|c| c.as_str()).unwrap_or("");
                let mut text = command.to_string();
                if !output.is_empty() {
                    text.push_str("\n\n");
                    text.push_str(&cap(output, 3000));
                }
                let title = if let Some(code) = exit {
                    format!("Command · exit {code}")
                } else if !status.is_empty() {
                    format!("Command · {status}")
                } else {
                    "Command".to_string()
                };
                let kind = if status == "failed" || exit.map(|c| c != 0).unwrap_or(false) { AgentEventKind::Error } else { AgentEventKind::Command };
                vec![AgentEvent::new(kind, &title, &cap(&text, 5000), "")]
            }
            "file_change" => {
                if started { return vec![]; }
                let text = if let Some(changes) = item.get("changes").and_then(|c| c.as_array()) {
                    changes.iter().filter_map(|c| {
                        let kind = c.get("kind").and_then(|k| k.as_str()).unwrap_or("change");
                        let path = c.get("path").and_then(|p| p.as_str()).unwrap_or("");
                        if path.is_empty() { None } else { Some(format!("{kind} {path}")) }
                    }).collect::<Vec<_>>().join("\n")
                } else {
                    content_text(item.get("changes"))
                };
                let text = if text.is_empty() { item.get("path").and_then(|p| p.as_str()).unwrap_or("").to_string() } else { text };
                vec![AgentEvent::new(AgentEventKind::Write, "File change", &cap(&text, 3000), "")]
            }
            "mcp_tool_call" => {
                if started { return vec![]; }
                let title = [item.get("server").and_then(|s| s.as_str()).unwrap_or(""), item.get("tool").and_then(|s| s.as_str()).unwrap_or("")]
                    .iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(".");
                let mut detail = String::new();
                if let Some(a) = item.get("arguments") { detail.push_str(&a.to_string()); }
                if let Some(r) = item.get("result") {
                    if !r.is_null() { detail.push_str("\n→ "); detail.push_str(&r.to_string()); }
                }
                vec![AgentEvent::new(AgentEventKind::Tool, if title.is_empty() { "MCP tool" } else { &title }, &cap(&detail, 4000), "")]
            }
            "web_search" => {
                let q = item.get("query").and_then(|q| q.as_str()).unwrap_or("");
                vec![AgentEvent::new(AgentEventKind::Read, "Web search", &cap(q, 2000), "")]
            }
            "error" => {
                let msg = item.get("message").and_then(|m| m.as_str()).map(|s| s.to_string()).unwrap_or_else(|| item.to_string());
                vec![AgentEvent::new(AgentEventKind::Error, "", &cap(&msg, 2000), "")]
            }
            _ => {
                if started { return vec![]; }
                let text = item.get("text").and_then(|t| t.as_str()).or_else(|| item.get("message").and_then(|t| t.as_str())).unwrap_or("");
                if text.is_empty() { vec![] } else { vec![AgentEvent::new(AgentEventKind::Info, item_type, &cap(text, 2000), "")] }
            }
        };
    }
    match ty {
        "error" => {
            let msg = v.pointer("/error/message").and_then(|m| m.as_str()).or_else(|| v.get("message").and_then(|m| m.as_str())).map(|s| s.to_string()).unwrap_or_else(|| v.to_string());
            vec![AgentEvent::new(AgentEventKind::Error, "", &cap(&msg, 2000), "")]
        }
        "turn.failed" => {
            let msg = v.pointer("/error/message").and_then(|m| m.as_str()).unwrap_or("The agent reported a failure.");
            vec![AgentEvent::new(AgentEventKind::Error, "Run failed", &cap(msg, 2000), "")]
        }
        "turn.completed" => {
            let text = v.get("usage").map(|u| u.to_string()).unwrap_or_default();
            vec![AgentEvent::new(AgentEventKind::Info, "Turn finished", &cap(&text, 500), "")]
        }
        "thread.started" => vec![AgentEvent::new(AgentEventKind::Info, "Thread started", "", "")],
        _ => vec![],
    }
}

fn handle_opencode_block(block: &Value) -> Vec<AgentEvent> {
    let ty = block.get("type").and_then(|t| t.as_str()).unwrap_or("");
    let name = block.get("name").and_then(|n| n.as_str()).or_else(|| block.get("tool").and_then(|n| n.as_str())).unwrap_or("");
    let state = block.get("state");
    let input = block.get("input").or_else(|| block.get("arguments")).or_else(|| state.and_then(|s| s.get("input")));

    if matches!(ty, "thinking" | "reasoning" | "thought") || block.get("reasoning").and_then(|r| r.as_str()).map(|s| !s.is_empty()).unwrap_or(false) {
        let text = block.get("thinking").and_then(|t| t.as_str())
            .or_else(|| block.get("reasoning").and_then(|t| t.as_str()))
            .or_else(|| block.get("text").and_then(|t| t.as_str()))
            .unwrap_or("");
        if !text.is_empty() {
            return vec![AgentEvent::new(AgentEventKind::Thought, "Thinking", &cap(text, 12_000), "")];
        }
    }
    if matches!(ty, "text" | "assistant_text") || (block.get("text").is_some() && block.get("tool").is_none() && name.is_empty()) {
        let text = block.get("text").and_then(|t| t.as_str()).unwrap_or("");
        if !text.is_empty() {
            return vec![AgentEvent::new(AgentEventKind::Output, "", &cap(text, 12_000), "")];
        }
    }
    if matches!(ty, "tool" | "tool_use" | "tool-call" | "tool_call") || (!name.is_empty() && input.is_some()) {
        let tool_name = if !name.is_empty() { name } else { block.get("tool").and_then(|t| t.as_str()).unwrap_or("tool") };
        let arg_json = input.cloned().unwrap_or_else(|| json!({})).to_string();
        let mut ev = classify_tool_event(tool_name, &arg_json);
        if let Some(st) = state {
            let status = st.get("status").and_then(|s| s.as_str()).unwrap_or("");
            let output = st.get("output").and_then(|s| s.as_str()).or_else(|| st.get("error").and_then(|s| s.as_str())).unwrap_or("");
            if status == "error" {
                ev.kind = AgentEventKind::Error;
            }
            if !output.is_empty() {
                let note = format!("{status}: {}", cap(output, 3000));
                ev.detail = if ev.detail.is_empty() { note } else { format!("{}\n{}", ev.detail, note) };
            } else if !status.is_empty() && status != "completed" {
                ev.title = format!("{} ({status})", ev.title);
            }
        }
        return vec![ev];
    }
    if ty == "tool_result" || (block.get("output").is_some() && block.get("output").and_then(|o| o.as_str()).map(|s| !s.is_empty()).unwrap_or(false)) {
        let out = block.get("output").and_then(|o| o.as_str()).map(|s| s.to_string()).unwrap_or_else(|| content_text(block.get("content")));
        let is_err = block.get("isError").and_then(|b| b.as_bool()).unwrap_or(false) || block.get("status").and_then(|s| s.as_str()) == Some("error");
        let title = block.get("tool").and_then(|t| t.as_str()).unwrap_or("Tool result");
        return vec![AgentEvent::new(if is_err { AgentEventKind::Error } else { AgentEventKind::Tool }, title, &cap(&out, 4000), "")];
    }
    if ty == "error" || block.get("error").is_some() {
        let msg = block.get("error").and_then(|e| e.as_str()).or_else(|| block.get("message").and_then(|m| m.as_str())).map(|s| s.to_string()).unwrap_or_else(|| block.to_string());
        return vec![AgentEvent::new(AgentEventKind::Error, "", &cap(&msg, 2000), "")];
    }
    if ty == "step-finish" || ty == "step_finish" {
        let cost = block.get("cost").and_then(|c| c.as_f64());
        let tokens = block.get("tokens");
        let mut parts = Vec::new();
        if let Some(c) = cost { parts.push(format!("cost ${c:.4}")); }
        if let Some(t) = tokens {
            let input = t.get("input").and_then(|v| v.as_i64()).unwrap_or(0);
            let output = t.get("output").and_then(|v| v.as_i64()).unwrap_or(0);
            if input + output > 0 { parts.push(format!("{input} in / {output} out tokens")); }
        }
        if !parts.is_empty() {
            return vec![AgentEvent::new(AgentEventKind::Info, "Step finished", &parts.join(" · "), "")];
        }
        return vec![];
    }
    if matches!(ty, "step-start" | "step_start" | "done" | "session" | "session.idle" | "message.completed") {
        return vec![];
    }
    if let Some(content) = block.get("content") {
        match content {
            Value::Array(items) => return items.iter().flat_map(handle_opencode_block).collect(),
            Value::String(s) => {
                if !s.is_empty() { return vec![AgentEvent::new(AgentEventKind::Output, "", &cap(s, 12_000), "")]; }
            }
            Value::Object(_) => return handle_opencode_block(content),
            _ => {}
        }
    }
    if let Some(parts) = block.get("parts").and_then(|p| p.as_array()) {
        return parts.iter().flat_map(handle_opencode_block).collect();
    }
    if let Some(text) = block.get("text").and_then(|t| t.as_str()) {
        if !text.is_empty() {
            return vec![AgentEvent::new(AgentEventKind::Output, "", &cap(text, 12_000), "")];
        }
    }
    if let Some(msg) = block.get("message").and_then(|m| m.as_str()) {
        if !msg.is_empty() {
            return vec![AgentEvent::new(AgentEventKind::Info, ty, &cap(msg, 1000), "")];
        }
    }
    vec![]
}

fn parse_opencode_event(v: &Value) -> Vec<AgentEvent> {
    let ty = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
    if let Some(part) = v.get("part") {
        if ty.starts_with("message.") || ty == "text" || ty == "tool_use" || ty == "step_start" || ty == "step_finish" || ty == "reasoning" {
            return handle_opencode_block(part);
        }
    }
    handle_opencode_block(v)
}

/// Parses one line of harness output. Deliberately forgiving: these CLIs change their JSON shapes every other Tuesday,
/// so anything unrecognised gets ignored instead of blowing up a whole run.
pub fn parse_agent_line(harness: AgentHarness, raw_line: &str) -> Vec<AgentEvent> {
    let line = raw_line.trim();
    if line.is_empty() {
        return vec![];
    }
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return vec![AgentEvent::new(AgentEventKind::Output, "", &cap(raw_line, 12_000), "")];
    };
    match harness {
        AgentHarness::Claude => parse_claude_event(&v),
        AgentHarness::Codex => parse_codex_event(&v),
        AgentHarness::OpenCode => parse_opencode_event(&v),
    }
}

pub fn events_to_json(events: &[AgentEvent]) -> String {
    serde_json::to_string(events).unwrap_or_else(|_| "[]".into())
}

#[cfg(test)]
pub fn events_from_json(raw: &str) -> Vec<AgentEvent> {
    serde_json::from_str(raw).unwrap_or_default()
}

/// True when [path] is a regular file the current user is allowed to execute.
pub fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Resolves the executable for a harness, honouring an optional user override path.
pub fn resolve_executable(harness: AgentHarness, override_path: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = override_path.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let path = PathBuf::from(p);
        if is_executable_file(&path) {
            return Some(path);
        }
        return None;
    }
    which::which(harness.executable()).ok()
}

pub fn detect_harnesses(overrides: &HashMap<String, String>) -> Vec<HarnessInfo> {
    let mut out = Vec::new();
    for h in [AgentHarness::OpenCode, AgentHarness::Claude, AgentHarness::Codex] {
        let path = resolve_executable(h, overrides.get(h.id()).map(|s| s.as_str()));
        let mut version = String::new();
        if let Some(p) = &path {
            if let Ok(output) = std::process::Command::new(p).arg("--version").output() {
                let text = String::from_utf8_lossy(&output.stdout);
                let line = text.lines().next().unwrap_or("").trim();
                version = line.chars().take(80).collect();
            }
        }
        out.push(HarnessInfo {
            id: h.id().into(),
            label: h.label().into(),
            executable: h.executable().into(),
            model_hint: h.model_hint().into(),
            found: path.is_some(),
            path: path.map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
            version,
        });
    }
    out
}

#[derive(Clone)]
struct RunningAgent {
    pid: u32,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct AgentManager {
    running: Mutex<HashMap<String, RunningAgent>>,
}

impl AgentManager {
    /// Signals the agent's process group to stop. Returns its pid when a run was active.
    pub fn stop(&self, run_id: &str) -> Option<u32> {
        let entry = self.running.lock().unwrap().get(run_id).cloned();
        if let Some(agent) = entry {
            agent.cancel.store(true, Ordering::Relaxed);
            if agent.pid > 0 {
                #[cfg(unix)]
                unsafe {
                    libc::kill(-(agent.pid as i32), libc::SIGTERM);
                }
            }
            Some(agent.pid)
        } else {
            None
        }
    }

    pub fn stop_all(&self) {
        let ids: Vec<String> = self.running.lock().unwrap().keys().cloned().collect();
        for id in ids {
            if let Some(pid) = self.stop(&id) {
                schedule_force_kill(pid);
            }
        }
    }
}

fn persist_run(db: &Database, run: &AgentRun, events: &[AgentEvent]) {
    let mut saved = run.clone();
    saved.events_json = events_to_json(events);
    saved.updated = now_ms();
    db.save_agent_run(&saved);
}

fn push_event(app: &AppHandle, db: &Database, run: &AgentRun, events: &Arc<Mutex<Vec<AgentEvent>>>, event: AgentEvent) {
    // Cap at 600 events per run. Past that the UI is just scrolling for sport and the DB row gets thicc.
    {
        let mut list = events.lock().unwrap();
        list.push(event.clone());
        if list.len() > 600 {
            let drain = list.len() - 600;
            list.drain(0..drain);
        }
        persist_run(db, run, &list);
    }
    let _ = app.emit("agent-event", AgentEventPayload { run_id: run.id.clone(), event });
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_agent_run(
    app: AppHandle,
    db: Arc<Database>,
    manager: Arc<AgentManager>,
    harness: AgentHarness,
    executable: PathBuf,
    workspace: PathBuf,
    prompt: String,
    model: String,
) -> Result<AgentRun, String> {
    let run_id = uuid::Uuid::new_v4().to_string();
    let now = now_ms();
    let run = AgentRun {
        id: run_id.clone(),
        harness: harness.id().into(),
        workspace: workspace.to_string_lossy().to_string(),
        prompt: prompt.clone(),
        model: model.clone(),
        status: "running".into(),
        events_json: "[]".into(),
        created: now,
        updated: now,
    };
    db.save_agent_run(&run);

    let mut cmd = tokio::process::Command::new(&executable);
    let args = build_agent_args(harness, &model);
    cmd.args(&args)
        .current_dir(&workspace)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if agent_prompt_via_stdin(harness) { Stdio::piped() } else { Stdio::null() })
        .kill_on_drop(true);
    #[cfg(unix)]
    unsafe {
        // Own process group (setsid) so stop() can kill the CLI and any helpers it spawned.
        // PDEATHSIG is the belt-and-suspenders: if Nivora dies, the agent goes with it.
        cmd.pre_exec(|| {
            libc::setsid();
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            let msg = format!("Could not start {}: {e}", harness.label());
            let ev = AgentEvent::new(AgentEventKind::Error, "Run failed", &msg, "");
            let failed = AgentRun {
                status: "error".into(),
                events_json: events_to_json(&[ev]),
                updated: now_ms(),
                ..run.clone()
            };
            db.save_agent_run(&failed);
            return Err(msg);
        }
    };
    let pid = child.id().unwrap_or(0);
    let cancel = Arc::new(AtomicBool::new(false));
    manager.running.lock().unwrap().insert(run_id.clone(), RunningAgent { pid, cancel: cancel.clone() });

    let events: Arc<Mutex<Vec<AgentEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let run_for_task = run.clone();
    let db_for_task = db.clone();
    let manager_for_task = manager.clone();
    let app_for_task = app.clone();

    tokio::spawn(async move {
        if agent_prompt_via_stdin(harness) {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(prompt.as_bytes()).await;
                let _ = stdin.write_all(b"\n").await;
                let _ = stdin.shutdown().await;
            }
        }
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let stdout_task = stdout.map(|out| {
            let app = app_for_task.clone();
            let db = db_for_task.clone();
            let run = run_for_task.clone();
            let events = events.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(out).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    for ev in parse_agent_line(harness, &line) {
                        push_event(&app, &db, &run, &events, ev);
                    }
                }
            })
        });
        let stderr_task = stderr.map(|err| {
            let app = app_for_task.clone();
            let db = db_for_task.clone();
            let run = run_for_task.clone();
            let events = events.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(err).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let trimmed = line.trim();
                    if trimmed.is_empty() { continue; }
                    let ev = AgentEvent::new(AgentEventKind::Info, "stderr", &cap(trimmed, 2000), "");
                    push_event(&app, &db, &run, &events, ev);
                }
            })
        });

        let wait_result = child.wait().await;
        if let Some(t) = stdout_task { let _ = t.await; }
        if let Some(t) = stderr_task { let _ = t.await; }

        let exit_code = wait_result.as_ref().ok().and_then(|s| s.code());
        let status = if cancel.load(Ordering::Relaxed) {
            "stopped"
        } else if wait_result.as_ref().map(|s| s.success()).unwrap_or(false) {
            "done"
        } else {
            "error"
        };
        if status == "error" {
            let msg = match &wait_result {
                Ok(s) => format!("{} exited with status {}", harness.label(), s.code().map(|c| c.to_string()).unwrap_or_else(|| "signal".into())),
                Err(e) => format!("Could not wait for {}: {e}", harness.label()),
            };
            push_event(&app_for_task, &db_for_task, &run_for_task, &events, AgentEvent::new(AgentEventKind::Error, "Run failed", &msg, ""));
        }
        let final_run = AgentRun { status: status.into(), updated: now_ms(), ..run_for_task.clone() };
        {
            let list = events.lock().unwrap();
            persist_run(&db_for_task, &final_run, &list);
        }
        manager_for_task.running.lock().unwrap().remove(&run_id);
        let _ = app_for_task.emit("agent-done", AgentDonePayload { run_id, status: status.into(), exit_code });
    });

    Ok(run)
}

/// SIGTERM was already sent; wait 800ms for the process group to clean up, then SIGKILL it.
pub fn schedule_force_kill(pid: u32) {
    if pid == 0 { return; }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(800));
        #[cfg(unix)]
        unsafe {
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_commands_without_auto_approval() {
        let opencode = build_agent_command(AgentHarness::OpenCode, "/usr/bin/opencode", "fix tests", "openai/gpt-4o");
        assert_eq!(opencode[0], "/usr/bin/opencode");
        for arg in ["run", "--format", "json", "--thinking", "--standalone", "--model", "openai/gpt-4o"] {
            assert!(opencode.contains(&arg.to_string()), "missing {arg}");
        }
        assert!(!opencode.iter().any(|a| a == "--auto" || a == "fix tests"));
        assert!(agent_prompt_via_stdin(AgentHarness::OpenCode));

        let claude = build_agent_command(AgentHarness::Claude, "/usr/bin/claude", "fix tests", "");
        for arg in ["-p", "--output-format", "stream-json", "--verbose"] {
            assert!(claude.contains(&arg.to_string()));
        }
        assert!(!claude.contains(&"fix tests".to_string()));
        assert!(agent_prompt_via_stdin(AgentHarness::Claude));

        let codex = build_agent_command(AgentHarness::Codex, "/usr/bin/codex", "fix tests", "gpt-5");
        for arg in ["exec", "--json", "--model", "gpt-5", "--", "fix tests"] {
            assert!(codex.contains(&arg.to_string()));
        }
    }

    #[test]
    fn parses_claude_stream_json() {
        let thought = parse_agent_line(AgentHarness::Claude, r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":"I should inspect the file"}]}}"#);
        assert_eq!(thought[0].kind, AgentEventKind::Thought);
        assert!(thought[0].text.contains("inspect"));

        let read = parse_agent_line(AgentHarness::Claude, r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Read","input":{"file_path":"src/Main.kt"}}]}}"#);
        assert_eq!(read[0].kind, AgentEventKind::Read);
        assert_eq!(read[0].text, "src/Main.kt");

        let write = parse_agent_line(AgentHarness::Claude, r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Edit","input":{"file_path":"a.txt","old_string":"a","new_string":"b"}}]}}"#);
        assert_eq!(write[0].kind, AgentEventKind::Write);

        let bash = parse_agent_line(AgentHarness::Claude, r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"ls -la"}}]}}"#);
        assert_eq!(bash[0].kind, AgentEventKind::Command);
        assert_eq!(bash[0].text, "ls -la");

        let text = parse_agent_line(AgentHarness::Claude, r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Done."}]}}"#);
        assert_eq!(text[0].kind, AgentEventKind::Output);
        assert_eq!(text[0].text, "Done.");

        let result = parse_agent_line(AgentHarness::Claude, r#"{"type":"result","subtype":"success","is_error":false,"num_turns":3,"total_cost_usd":0.0123}"#);
        assert_eq!(result[0].kind, AgentEventKind::Info);
        assert!(result[0].text.contains("3 turns"));

        let error = parse_agent_line(AgentHarness::Claude, r#"{"type":"result","is_error":true,"result":"rate limited"}"#);
        assert_eq!(error[0].kind, AgentEventKind::Error);
        assert!(error[0].text.contains("rate limited"));

        let tool_result = parse_agent_line(AgentHarness::Claude, r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"file contents","is_error":false}]}}"#);
        assert_eq!(tool_result[0].kind, AgentEventKind::Tool);
        assert!(tool_result[0].text.contains("file contents"));
    }

    #[test]
    fn parses_codex_json_events() {
        let msg = parse_agent_line(AgentHarness::Codex, r#"{"type":"item.completed","item":{"id":"1","type":"agent_message","text":"All tests pass."}}"#);
        assert_eq!(msg[0].kind, AgentEventKind::Output);
        assert_eq!(msg[0].text, "All tests pass.");

        let reasoning = parse_agent_line(AgentHarness::Codex, r#"{"type":"item.completed","item":{"id":"2","type":"reasoning","text":"Checking edge cases"}}"#);
        assert_eq!(reasoning[0].kind, AgentEventKind::Thought);

        let cmd = parse_agent_line(AgentHarness::Codex, r#"{"type":"item.completed","item":{"id":"3","type":"command_execution","command":"gradle test","aggregated_output":"OK","exit_code":0,"status":"completed"}}"#);
        assert_eq!(cmd[0].kind, AgentEventKind::Command);
        assert!(cmd[0].text.contains("gradle test"));
        assert!(cmd[0].text.contains("OK"));

        let failed = parse_agent_line(AgentHarness::Codex, r#"{"type":"item.completed","item":{"id":"4","type":"command_execution","command":"false","aggregated_output":"","exit_code":1,"status":"failed"}}"#);
        assert_eq!(failed[0].kind, AgentEventKind::Error);

        let change = parse_agent_line(AgentHarness::Codex, r#"{"type":"item.completed","item":{"id":"5","type":"file_change","changes":[{"path":"a.kt","kind":"update"}]}}"#);
        assert_eq!(change[0].kind, AgentEventKind::Write);
        assert!(change[0].text.contains("a.kt"));

        let failed_turn = parse_agent_line(AgentHarness::Codex, r#"{"type":"turn.failed","error":{"message":"not logged in"}}"#);
        assert_eq!(failed_turn[0].kind, AgentEventKind::Error);
        assert!(failed_turn[0].text.contains("not logged in"));

        let started = parse_agent_line(AgentHarness::Codex, r#"{"type":"item.started","item":{"id":"3","type":"command_execution","command":"ls"}}"#);
        assert!(started.is_empty());
    }

    #[test]
    fn parses_opencode_json_and_plain_text() {
        let text = parse_agent_line(AgentHarness::OpenCode, r#"{"type":"text","text":"Hello from OpenCode"}"#);
        assert_eq!(text[0].kind, AgentEventKind::Output);

        let thinking = parse_agent_line(AgentHarness::OpenCode, r#"{"type":"thinking","text":"Let me look"}"#);
        assert_eq!(thinking[0].kind, AgentEventKind::Thought);

        let read = parse_agent_line(AgentHarness::OpenCode, r#"{"type":"tool","tool":"read","input":{"file_path":"README.md"}}"#);
        assert_eq!(read[0].kind, AgentEventKind::Read);
        assert_eq!(read[0].text, "README.md");

        let part = parse_agent_line(AgentHarness::OpenCode, r#"{"type":"message.part.updated","part":{"type":"tool","tool":"bash","state":{"status":"completed","input":{"command":"pwd"},"output":"/home"}}}"#);
        assert_eq!(part[0].kind, AgentEventKind::Command);
        assert_eq!(part[0].text, "pwd");
        assert!(part[0].detail.contains("/home"));

        let part_text = parse_agent_line(AgentHarness::OpenCode, r#"{"type":"text","part":{"type":"text","text":"Final answer"}}"#);
        assert_eq!(part_text[0].kind, AgentEventKind::Output);
        assert_eq!(part_text[0].text, "Final answer");

        let step = parse_agent_line(AgentHarness::OpenCode, r#"{"type":"step_finish","part":{"type":"step-finish","cost":0.002,"tokens":{"input":10,"output":5}}}"#);
        assert_eq!(step[0].kind, AgentEventKind::Info);
        assert!(step[0].text.contains("cost"));

        let plain = parse_agent_line(AgentHarness::OpenCode, "plain text output");
        assert_eq!(plain[0].kind, AgentEventKind::Output);
        assert_eq!(plain[0].text, "plain text output");
        assert!(parse_agent_line(AgentHarness::OpenCode, "   ").is_empty());
    }

    #[test]
    fn executable_check_requires_regular_executable_file() {
        let dir = std::env::temp_dir().join(format!("nivora-exec-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let plain = dir.join("plain.txt");
        std::fs::write(&plain, "not executable").unwrap();
        let script = dir.join("fake-opencode");
        std::fs::write(&script, "#!/bin/sh\necho hi\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert!(!is_executable_file(&plain));
        assert!(!is_executable_file(&dir));
        assert!(!is_executable_file(&dir.join("missing")));
        assert!(is_executable_file(&script));
        // An override pointing at a non-executable file is rejected instead of used.
        assert_eq!(resolve_executable(AgentHarness::OpenCode, Some(plain.to_string_lossy().as_ref())), None);
        assert_eq!(resolve_executable(AgentHarness::OpenCode, Some(script.to_string_lossy().as_ref())), Some(script.clone()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn event_json_roundtrip() {
        let events = vec![
            AgentEvent::new(AgentEventKind::Thought, "Thinking", "hmm", ""),
            AgentEvent::new(AgentEventKind::Read, "Read", "a.kt", ""),
        ];
        let json = events_to_json(&events);
        assert_eq!(events_from_json(&json), events);
        assert!(events_from_json("not json").is_empty());
    }
}
