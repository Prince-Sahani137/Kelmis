use crate::agents::{AgentEvent, AgentEventKind};
use crate::db::Provider;
use crate::security::redact_secrets;
use futures_util::StreamExt;
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProviderInfo {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub base_url: String,
    pub enabled: bool,
    pub builtin: bool,
    pub requires_key: bool,
    pub has_key: bool,
    pub models: Vec<String>,
}

#[derive(Debug)]
pub struct StreamOutcome {
    pub content: String,
    pub cancelled: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    OpenAi,
    Anthropic,
    Gemini,
}

pub fn provider_kind(kind: &str) -> Result<ProviderKind, String> {
    match kind {
        "openai" => Ok(ProviderKind::OpenAi),
        "anthropic" => Ok(ProviderKind::Anthropic),
        "gemini" => Ok(ProviderKind::Gemini),
        other => Err(format!("Unsupported provider type: {other}")),
    }
}

pub fn build_http_client() -> Result<reqwest::Client, String> {
    // 15s connect timeout. If DNS or the network is cooked, fail fast instead of hanging the UI for a minute.
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .user_agent("Kelmis/0.1 (Linux desktop)")
        .build()
        .map_err(|e| format!("Could not create HTTP client: {e}"))
}

fn endpoint_error(status: reqwest::StatusCode, body: &str) -> String {
    let clean = redact_secrets(body.trim());
    let short: String = clean.chars().take(600).collect();
    if short.is_empty() {
        format!("Provider returned HTTP {}", status.as_u16())
    } else {
        format!("Provider returned HTTP {}: {}", status.as_u16(), short)
    }
}

// Providers can be picky about two messages with the same role in a row (looking at you, Anthropic),
// so glue consecutive same-role messages together. It's all just text, lowkey reads the same either way.
fn normalize_messages(messages: &[ChatMessage]) -> Vec<ChatMessage> {
    let mut out: Vec<ChatMessage> = Vec::new();
    for m in messages {
        if m.content.trim().is_empty() {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if last.role == m.role {
                last.content.push_str("\n\n");
                last.content.push_str(&m.content);
                continue;
            }
        }
        out.push(m.clone());
    }
    out
}

fn openai_messages(system: &str, messages: &[ChatMessage]) -> Vec<Value> {
    let mut out = Vec::new();
    if !system.trim().is_empty() {
        out.push(json!({"role": "system", "content": system}));
    }
    for m in normalize_messages(messages) {
        out.push(json!({"role": m.role, "content": m.content}));
    }
    out
}

fn anthropic_messages(messages: &[ChatMessage]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for m in normalize_messages(messages) {
        let role = if m.role == "assistant" { "assistant" } else { "user" };
        out.push(json!({"role": role, "content": m.content}));
    }
    // Anthropic insists the first message comes from the user. If history starts with an assistant reply, shove a "Continue." in front.
    if out.first().map(|m| m["role"] == "assistant").unwrap_or(false) {
        out.insert(0, json!({"role": "user", "content": "Continue."}));
    }
    out
}

fn gemini_contents(messages: &[ChatMessage]) -> Vec<Value> {
    normalize_messages(messages)
        .into_iter()
        .map(|m| {
            let role = if m.role == "assistant" { "model" } else { "user" };
            json!({"role": role, "parts": [{"text": m.content}]})
        })
        .collect()
}

fn anthropic_base(base: &str) -> String {
    let b = base.trim_end_matches('/');
    if b.ends_with("/v1") { b.to_string() } else { format!("{b}/v1") }
}

fn gemini_base(base: &str) -> String {
    let b = base.trim_end_matches('/');
    if b.ends_with("/v1beta") { b.to_string() } else { format!("{b}/v1beta") }
}

fn openai_base(base: &str) -> String {
    base.trim_end_matches('/').to_string()
}

fn require_key(provider: &Provider, api_key: &str) -> Result<(), String> {
    if provider.requires_key && api_key.trim().is_empty() {
        return Err(format!("Add an API key for {} in Settings first.", provider.name));
    }
    if provider.base_url.trim().is_empty() {
        return Err(format!("Set a base URL for {} in Settings first.", provider.name));
    }
    Ok(())
}

/// Fetches the available chat models from the provider and returns their ids.
pub async fn fetch_models(client: &reqwest::Client, provider: &Provider, api_key: &str) -> Result<Vec<String>, String> {
    require_key(provider, api_key)?;
    let kind = provider_kind(&provider.kind)?;
    let mut models: Vec<String> = Vec::new();
    match kind {
        ProviderKind::OpenAi => {
            let url = format!("{}/models", openai_base(&provider.base_url));
            let mut req = client.get(&url).timeout(Duration::from_secs(30));
            if !api_key.trim().is_empty() {
                req = req.bearer_auth(api_key.trim());
            }
            let resp = req.send().await.map_err(|e| format!("Could not reach {}: {}", provider.name, redact_secrets(&e.to_string())))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(endpoint_error(status, &text));
            }
            let v: Value = serde_json::from_str(&text).map_err(|_| "The provider returned an unexpected models response.".to_string())?;
            let arr = v.get("data").and_then(|d| d.as_array()).or_else(|| v.get("models").and_then(|d| d.as_array()));
            if let Some(arr) = arr {
                for item in arr {
                    let id = item.get("id").and_then(|x| x.as_str()).or_else(|| item.get("name").and_then(|x| x.as_str())).unwrap_or("");
                    if !id.is_empty() {
                        models.push(id.to_string());
                    }
                }
            }
        }
        ProviderKind::Anthropic => {
            let base = anthropic_base(&provider.base_url);
            let mut after: Option<String> = None;
            for _ in 0..4 {
                let mut url = format!("{base}/models?limit=100");
                if let Some(a) = &after {
                    url.push_str(&format!("&after_id={}", utf8_percent_encode(a, NON_ALPHANUMERIC)));
                }
                let resp = client
                    .get(&url)
                    .header("x-api-key", api_key.trim())
                    .header("anthropic-version", "2023-06-01")
                    .timeout(Duration::from_secs(30))
                    .send()
                    .await
                    .map_err(|e| format!("Could not reach {}: {}", provider.name, redact_secrets(&e.to_string())))?;
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                if !status.is_success() {
                    return Err(endpoint_error(status, &text));
                }
                let v: Value = serde_json::from_str(&text).map_err(|_| "The provider returned an unexpected models response.".to_string())?;
                if let Some(arr) = v.get("data").and_then(|d| d.as_array()) {
                    for item in arr {
                        if let Some(id) = item.get("id").and_then(|x| x.as_str()) {
                            models.push(id.to_string());
                        }
                    }
                }
                let has_more = v.get("has_more").and_then(|x| x.as_bool()).unwrap_or(false);
                let last = v.get("last_id").and_then(|x| x.as_str()).map(|s| s.to_string());
                if has_more && last.is_some() && last != after {
                    after = last;
                } else {
                    break;
                }
            }
        }
        ProviderKind::Gemini => {
            let base = gemini_base(&provider.base_url);
            let url = format!("{base}/models?pageSize=200&key={}", utf8_percent_encode(api_key.trim(), NON_ALPHANUMERIC));
            let resp = client.get(&url).timeout(Duration::from_secs(30)).send().await
                .map_err(|e| format!("Could not reach {}: {}", provider.name, redact_secrets(&e.to_string())))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(endpoint_error(status, &text));
            }
            let v: Value = serde_json::from_str(&text).map_err(|_| "The provider returned an unexpected models response.".to_string())?;
            if let Some(arr) = v.get("models").and_then(|d| d.as_array()) {
                for item in arr {
                    let supported = item.get("supportedGenerationMethods").and_then(|m| m.as_array())
                        .map(|a| a.iter().any(|x| x.as_str() == Some("generateContent"))).unwrap_or(true);
                    if !supported { continue; }
                    if let Some(name) = item.get("name").and_then(|x| x.as_str()) {
                        models.push(name.trim_start_matches("models/").to_string());
                    }
                }
            }
        }
    }
    // Drop the non-chat models (embeddings, TTS, image gen, ...). Nobody has ever opened a chat picker wanting text-embedding-3-small.
    let lower_noise = ["embed", "whisper", "tts", "dall-e", "moderation", "transcribe", "realtime", "audio", "image", "sora"];
    models.retain(|m| !lower_noise.iter().any(|n| m.to_lowercase().contains(n)));
    models.sort_by_key(|m| m.to_lowercase());
    models.dedup();
    models.truncate(300);
    if models.is_empty() {
        return Err("The provider returned no chat models.".into());
    }
    Ok(models)
}

/// Streams a chat completion from the provider. [on_delta] is called for every text delta.
#[allow(clippy::too_many_arguments)]
pub async fn stream_chat(
    client: &reqwest::Client,
    provider: &Provider,
    api_key: &str,
    model: &str,
    system: &str,
    messages: &[ChatMessage],
    cancel: Arc<AtomicBool>,
    on_delta: &mut (dyn FnMut(&str) + Send),
    on_activity: &mut (dyn FnMut(usize, &AgentEvent) + Send),
) -> Result<StreamOutcome, String> {
    require_key(provider, api_key)?;
    if model.trim().is_empty() {
        return Err("Choose a model first.".into());
    }
    let kind = provider_kind(&provider.kind)?;
    let key = api_key.trim();
    let mut content = String::new();

    // Each provider gets its own request shape. Response parsing lives in process_sse_data below.
    let request = match kind {
        ProviderKind::OpenAi => {
            let url = format!("{}/chat/completions", openai_base(&provider.base_url));
            let body = json!({
                "model": model,
                "messages": openai_messages(system, messages),
                "stream": true,
            });
            let mut req = client.post(&url).header("Content-Type", "application/json").header("X-Title", "Kelmis").json(&body);
            if !key.is_empty() {
                req = req.bearer_auth(key);
            }
            req
        }
        ProviderKind::Anthropic => {
            let url = format!("{}/messages", anthropic_base(&provider.base_url));
            let mut body = json!({
                "model": model,
                "max_tokens": 4096,
                "messages": anthropic_messages(messages),
                "stream": true,
            });
            if !system.trim().is_empty() {
                body["system"] = json!(system);
            }
            client.post(&url)
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01")
                .header("Content-Type", "application/json")
                .json(&body)
        }
        ProviderKind::Gemini => {
            let base = gemini_base(&provider.base_url);
            let m = model.trim().trim_start_matches("models/");
            let url = format!("{base}/models/{}:streamGenerateContent?alt=sse&key={}", utf8_percent_encode(m, NON_ALPHANUMERIC), utf8_percent_encode(key, NON_ALPHANUMERIC));
            let mut body = json!({
                "contents": gemini_contents(messages),
            });
            if !system.trim().is_empty() {
                body["system_instruction"] = json!({"parts": [{"text": system}]});
            }
            client.post(&url).header("Content-Type", "application/json").json(&body)
        }
    };

    let resp = request.send().await.map_err(|e| format!("Could not reach {}: {}", provider.name, redact_secrets(&e.to_string())))?;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(endpoint_error(status, &text));
    }

    let mut stream = resp.bytes_stream();
    // Buffer raw bytes and split on newlines before decoding. Decoding chunk-by-chunk would corrupt
    // any multi-byte UTF-8 character that happens to straddle two network packets. Ask me how I know.
    let mut buf: Vec<u8> = Vec::new();
    let mut done = false;
    let mut last_data = std::time::Instant::now();
    let mut act = ActivityState::new(on_activity);
    let handle_line = |line: &str, content: &mut String, on_delta: &mut (dyn FnMut(&str) + Send), act: &mut ActivityState| -> Result<bool, String> {
        let Some(data) = line.strip_prefix("data:") else { return Ok(false) };
        let stop = process_sse_data(kind, data, content, on_delta, act)?;
        if content.len() > MAX_STREAM_CHARS {
            return Err("The provider response was too long (limit 2,000,000 characters).".into());
        }
        Ok(stop)
    };

    loop {
        if cancel.load(Ordering::Relaxed) {
            act.flush_thought();
            return Ok(StreamOutcome { content, cancelled: true });
        }
        // Poll in 200ms slices instead of awaiting the stream forever, so Stop still works when a provider goes quiet.
        let next = match tokio::time::timeout(Duration::from_millis(200), stream.next()).await {
            Ok(next) => next,
            Err(_) => {
                if last_data.elapsed() >= STREAM_IDLE_TIMEOUT {
                    return Err(format!(
                        "The provider stopped responding (no data for {} seconds).",
                        STREAM_IDLE_TIMEOUT.as_secs()
                    ));
                }
                continue;
            }
        };
        let Some(chunk) = next else { break };
        last_data = std::time::Instant::now();
        let bytes = chunk.map_err(|e| format!("Stream interrupted: {}", redact_secrets(&e.to_string())))?;
        buf.extend_from_slice(&bytes);
        while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
            let mut line_bytes: Vec<u8> = buf.drain(..=pos).collect();
            line_bytes.pop(); // trailing newline
            let line = String::from_utf8_lossy(&line_bytes);
            if handle_line(line.trim_end_matches('\r'), &mut content, on_delta, &mut act)? {
                done = true;
                break;
            }
        }
        if done {
            break;
        }
    }
    // Some servers skip the trailing newline on the last event, so handle the leftover bytes too.
    if !done && !buf.is_empty() {
        let line = String::from_utf8_lossy(&buf);
        let _ = handle_line(line.trim_end_matches(['\r', '\n']), &mut content, on_delta, &mut act)?;
    }
    act.flush_thought();
    if cancel.load(Ordering::Relaxed) {
        return Ok(StreamOutcome { content, cancelled: true });
    }
    Ok(StreamOutcome { content, cancelled: false })
}

/// Maximum characters accepted from a single streamed response.
const MAX_STREAM_CHARS: usize = 2_000_000;

/// How long a stream may stay silent before it is treated as stalled.
const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(120);

/// Streams real model reasoning into compact activity events. Only observed thinking is recorded — never invented.
const MAX_THOUGHT_CHARS: usize = 12_000;
const THOUGHT_EMIT_EVERY: usize = 1024;

struct ActivityState<'a> {
    next: usize,
    thought_idx: Option<usize>,
    thought_text: String,
    last_emit: usize,
    on_activity: &'a mut (dyn FnMut(usize, &AgentEvent) + Send),
}

impl<'a> ActivityState<'a> {
    fn new(on_activity: &'a mut (dyn FnMut(usize, &AgentEvent) + Send)) -> Self {
        Self { next: 0, thought_idx: None, thought_text: String::new(), last_emit: 0, on_activity }
    }

    fn thinking(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let idx = match self.thought_idx {
            Some(i) => i,
            None => {
                let i = self.next;
                self.next += 1;
                self.thought_idx = Some(i);
                i
            }
        };
        let room = MAX_THOUGHT_CHARS.saturating_sub(self.thought_text.chars().count());
        if room > 0 {
            self.thought_text.extend(text.chars().take(room));
        }
        let len = self.thought_text.chars().count();
        if self.last_emit == 0 || len.saturating_sub(self.last_emit) >= THOUGHT_EMIT_EVERY {
            self.last_emit = len;
            let ev = AgentEvent { kind: AgentEventKind::Thought, title: "Thinking".into(), text: self.thought_text.clone(), detail: String::new() };
            (self.on_activity)(idx, &ev);
        }
    }

    fn flush_thought(&mut self) {
        let Some(idx) = self.thought_idx.take() else { return };
        let text = std::mem::take(&mut self.thought_text);
        self.last_emit = 0;
        if !text.is_empty() {
            let ev = AgentEvent { kind: AgentEventKind::Thought, title: "Thinking".into(), text, detail: String::new() };
            (self.on_activity)(idx, &ev);
        }
    }
}

/// Handles one SSE `data:` payload and appends any text delta to [content].
/// Returns `Ok(true)` when the provider says the stream is done.
fn process_sse_data(
    kind: ProviderKind,
    data: &str,
    content: &mut String,
    on_delta: &mut (dyn FnMut(&str) + Send),
    act: &mut ActivityState,
) -> Result<bool, String> {
    let data = data.trim();
    if data.is_empty() {
        return Ok(false);
    }
    if data == "[DONE]" {
        return Ok(true);
    }
    let Ok(v) = serde_json::from_str::<Value>(data) else {
        return Ok(false);
    };
    let mut push = |text: &str| {
        if !text.is_empty() {
            content.push_str(text);
            on_delta(text);
        }
    };
    match kind {
        ProviderKind::OpenAi => {
            if let Some(err) = v.get("error") {
                let msg = err.get("message").and_then(|m| m.as_str()).unwrap_or("Provider error");
                return Err(redact_secrets(msg));
            }
            if let Some(delta) = v.pointer("/choices/0/delta") {
                // Reasoning models (DeepSeek, OpenRouter, vLLM, ...) stream thought tokens separately.
                let reasoning = delta.get("reasoning_content").or_else(|| delta.get("reasoning")).or_else(|| delta.get("thinking")).and_then(|r| r.as_str());
                if let Some(text) = reasoning {
                    act.thinking(text);
                }
                if let Some(text) = delta.get("content").and_then(|c| c.as_str()) {
                    act.flush_thought();
                    push(text);
                }
            }
        }
        ProviderKind::Anthropic => match v.get("type").and_then(|t| t.as_str()).unwrap_or("") {
            "content_block_delta" => {
                if let Some(text) = v.pointer("/delta/thinking").and_then(|c| c.as_str()) {
                    act.thinking(text);
                } else if let Some(text) = v.pointer("/delta/text").and_then(|c| c.as_str()) {
                    act.flush_thought();
                    push(text);
                }
            }
            "content_block_start" => {
                let block = v.get("content_block");
                if block.and_then(|b| b.get("type")).and_then(|t| t.as_str()) == Some("redacted_thinking") {
                    act.thinking("(redacted)");
                } else if let Some(text) = block.and_then(|b| b.get("thinking")).and_then(|c| c.as_str()) {
                    act.thinking(text);
                } else if let Some(text) = v.pointer("/content_block/text").and_then(|c| c.as_str()) {
                    act.flush_thought();
                    push(text);
                }
            }
            "content_block_stop" => act.flush_thought(),
            "error" => {
                let msg = v.pointer("/error/message").and_then(|m| m.as_str()).unwrap_or("Provider error");
                return Err(redact_secrets(msg));
            }
            "message_stop" => return Ok(true),
            _ => {}
        },
        ProviderKind::Gemini => {
            if let Some(err) = v.get("error") {
                let msg = err.get("message").and_then(|m| m.as_str()).unwrap_or("Provider error");
                return Err(redact_secrets(msg));
            }
            if let Some(reason) = v.pointer("/promptFeedback/blockReason").and_then(|r| r.as_str()) {
                return Err(format!("The prompt was blocked by Gemini ({reason})."));
            }
            if let Some(parts) = v.pointer("/candidates/0/content/parts").and_then(|p| p.as_array()) {
                for part in parts {
                    if let Some(text) = part.get("text").and_then(|t| t.as_str()) {
                        if part.get("thought").and_then(|b| b.as_bool()).unwrap_or(false) {
                            act.thinking(text);
                        } else {
                            act.flush_thought();
                            push(text);
                        }
                    }
                }
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    fn provider(kind: &str, base: &str) -> Provider {
        Provider { id: "test".into(), name: "Test".into(), kind: kind.into(), base_url: base.into(), enabled: true, builtin: false, requires_key: true, created: 0 }
    }

    /// Serves one HTTP response with the given content type and body, then exits.
    fn serve_once(status: &'static str, content_type: &'static str, body: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut socket, _)) = listener.accept() {
                let mut buf = [0u8; 8192];
                let _ = socket.read(&mut buf);
                let resp = format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(resp.as_bytes());
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn streams_openai_sse_and_handles_errors() {
        let base = serve_once("200 OK", "text/event-stream",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\ndata: [DONE]\n\n");
        let client = build_http_client().unwrap();
        let p = provider("openai", &format!("{base}/v1"));
        let mut deltas = Vec::new();
        let out = stream_chat(&client, &p, "sk-test", "gpt-4o", "system", &[ChatMessage { role: "user".into(), content: "hi".into() }], Arc::new(AtomicBool::new(false)), &mut |d| deltas.push(d.to_string()), &mut |_, _| {}).await.unwrap();
        assert_eq!(out.content, "Hello");
        assert_eq!(deltas, vec!["Hel", "lo"]);
        assert!(!out.cancelled);

        let base = serve_once("401 Unauthorized", "application/json", "{\"error\":{\"message\":\"bad key sk-secret123456\"}}");
        let p = provider("openai", &format!("{base}/v1"));
        let err = stream_chat(&client, &p, "sk-test", "gpt-4o", "", &[ChatMessage { role: "user".into(), content: "hi".into() }], Arc::new(AtomicBool::new(false)), &mut |_| {}, &mut |_, _| {}).await.unwrap_err();
        assert!(err.contains("401"));
        assert!(!err.contains("sk-secret123456"));
    }

    #[tokio::test]
    async fn streams_reasoning_tokens_as_activity() {
        let base = serve_once("200 OK", "text/event-stream",
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"First think. \"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Second think.\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"Answer\"}}]}\n\ndata: [DONE]\n\n");
        let client = build_http_client().unwrap();
        let p = provider("openai", &format!("{base}/v1"));
        let mut activity: Vec<(usize, AgentEvent)> = Vec::new();
        let out = stream_chat(
            &client,
            &p,
            "sk-test",
            "deepseek-reasoner",
            "",
            &[ChatMessage { role: "user".into(), content: "hi".into() }],
            Arc::new(AtomicBool::new(false)),
            &mut |_| {},
            &mut |i, ev| activity.push((i, ev.clone())),
        )
        .await
        .unwrap();
        assert_eq!(out.content, "Answer");
        assert_eq!(activity.len(), 2, "streaming preview plus final flush reuse one thought slot");
        assert!(activity.iter().all(|(idx, _)| *idx == 0));
        let (idx, ev) = activity.last().unwrap();
        assert_eq!(*idx, 0);
        assert_eq!(ev.kind, AgentEventKind::Thought);
        assert_eq!(ev.text, "First think. Second think.");
    }

    #[tokio::test]
    async fn streams_anthropic_and_gemini_shapes() {
        let base = serve_once("200 OK", "text/event-stream",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Hi \"}}\n\nevent: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"there\"}}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n");
        let client = build_http_client().unwrap();
        let p = provider("anthropic", &base);
        let out = stream_chat(&client, &p, "sk-ant-test", "claude-sonnet-4-5", "", &[ChatMessage { role: "user".into(), content: "hi".into() }], Arc::new(AtomicBool::new(false)), &mut |_| {}, &mut |_, _| {}).await.unwrap();
        assert_eq!(out.content, "Hi there");

        let base = serve_once("200 OK", "text/event-stream",
            "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Gem\"}]}}]}\n\ndata: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"ini\"}]}}]}\n\n");
        let p = provider("gemini", &base);
        let out = stream_chat(&client, &p, "AIza-test", "gemini-2.5-flash", "", &[ChatMessage { role: "user".into(), content: "hi".into() }], Arc::new(AtomicBool::new(false)), &mut |_| {}, &mut |_, _| {}).await.unwrap();
        assert_eq!(out.content, "Gemini");
    }

    #[tokio::test]
    async fn cancellation_stops_streaming() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            if let Ok((mut socket, _)) = listener.accept() {
                let mut buf = [0u8; 8192];
                let _ = socket.read(&mut buf);
                let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"first\"}}]}\n\n");
                let _ = socket.flush();
                let _ = rx.recv_timeout(Duration::from_secs(5));
            }
        });
        let client = build_http_client().unwrap();
        let p = provider("openai", &format!("http://{addr}/v1"));
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = cancel.clone();
        let out = stream_chat(&client, &p, "sk-test", "gpt-4o", "", &[ChatMessage { role: "user".into(), content: "hi".into() }], cancel, &mut |_| { c2.store(true, Ordering::Relaxed); }, &mut |_, _| {}).await.unwrap();
        assert!(out.cancelled);
        assert_eq!(out.content, "first");
        let _ = tx.send(());
    }

    #[tokio::test]
    async fn handles_multibyte_chars_split_across_chunks_and_missing_final_newline() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut socket, _)) = listener.accept() {
                let mut buf = [0u8; 8192];
                let _ = socket.read(&mut buf);
                let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
                let _ = socket.write_all(head.as_bytes());
                // The second SSE event intentionally has no trailing newline, and the
                // writes are cut inside the two-byte "e-acute" and the four-byte crab emoji.
                let body = "data: {\"choices\":[{\"delta\":{\"content\":\"caf\u{00e9} \u{2014} \u{1f980}\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"!\"}}]}";
                let bytes = body.as_bytes();
                let c3 = bytes.iter().position(|b| *b == 0xc3).unwrap();
                let f0 = bytes.iter().position(|b| *b == 0xf0).unwrap();
                let mut start = 0;
                for cut in [c3 + 1, f0 + 2, bytes.len()] {
                    let _ = socket.write_all(&bytes[start..cut]);
                    let _ = socket.flush();
                    std::thread::sleep(Duration::from_millis(20));
                    start = cut;
                }
            }
        });
        let client = build_http_client().unwrap();
        let p = provider("openai", &format!("http://{addr}/v1"));
        let mut deltas: Vec<String> = Vec::new();
        let out = stream_chat(&client, &p, "sk-test", "gpt-4o", "", &[ChatMessage { role: "user".into(), content: "hi".into() }], Arc::new(AtomicBool::new(false)), &mut |d| deltas.push(d.to_string()), &mut |_, _| {}).await.unwrap();
        assert_eq!(out.content, "caf\u{00e9} \u{2014} \u{1f980}!");
        assert_eq!(deltas.concat(), out.content);
    }

    #[tokio::test]
    async fn fetches_openai_models_and_filters_noise() {
        let base = serve_once("200 OK", "application/json", "{\"data\":[{\"id\":\"gpt-4o\"},{\"id\":\"text-embedding-3-small\"},{\"id\":\"gpt-4o-mini\"}]}");
        let client = build_http_client().unwrap();
        let p = provider("openai", &format!("{base}/v1"));
        let models = fetch_models(&client, &p, "sk-test").await.unwrap();
        assert_eq!(models, vec!["gpt-4o", "gpt-4o-mini"]);
    }
}
