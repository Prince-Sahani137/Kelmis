mod agents;
mod commands;
mod db;
mod files;
mod git;
mod github;
mod mcp;
mod memory;
mod music;
mod providers;
mod security;
mod events;
mod approvals;
mod audit;
mod checkpoints;
mod sessions;
mod tasks;
mod terminal;
mod verify;
mod worktrees;
mod diagnostics;
mod skills;
mod telemetry;

use agents::{AgentHarness, AgentManager, AgentRunRequest, HarnessInfo};
use sessions::SessionManager;
use terminal::TerminalManager;
use verify::VerificationManager;
use db::{AgentRun, Conversation, ConversationSummary, Database, McpServer, Memory, Message, Project, Provider};
use files::{FileContent, FileWriteResult, PreviewInfo, PreviewServer};
use git::{format_diff_for_ai, CommitDetail, DiffFile, GitCommit, GitService};
use mcp::{McpApplyResult, McpCurated, McpServerInfo};
use memory::{MemoryGraph, ObsidianExportResult, ObsidianImportResult};
use music::{MusicPlayer, MusicState};
use providers::{ChatMessage, ProviderInfo};
use security::{now_ms, redact_secrets, slugify, validate_base_url, validate_mcp_url, validate_workspace, KeyringStore, SecretStore};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

pub struct AppState {
    db: Arc<Database>,
    http: reqwest::Client,
    secrets: Arc<dyn SecretStore>,
    agents: Arc<AgentManager>,
    music: Arc<MusicPlayer>,
    preview: Mutex<Option<PreviewServer>>,
    cancels: Mutex<HashMap<String, Arc<AtomicBool>>>,
    sessions: Arc<SessionManager>,
    terminals: Arc<TerminalManager>,
    verifications: Arc<VerificationManager>,
}

impl AppState {
    fn new() -> Result<Self, String> {
        // Data lives in $XDG_DATA_HOME/kelmis (KELMIS_DATA_DIR overrides it for tests).
        // One SQLite file, no server, no fuss. Legacy NIVORA_DATA_DIR is still honoured.
        let base = std::env::var("KELMIS_DATA_DIR")
            .or_else(|_| std::env::var("NIVORA_DATA_DIR"))
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .or_else(|| dirs::data_dir().map(|d| d.join("kelmis")))
            .unwrap_or_else(|| PathBuf::from(".kelmis"));
        let data_dir = dirs::data_dir();
        // One-time copy of the old Kelmis data folder so existing chats/settings survive the rename.
        if !base.join("kelmis.db").exists() {
            if let Some(root) = &data_dir {
                let old = root.join("nivora").join("kelmis.db");
                if old.exists() {
                    let _ = std::fs::create_dir_all(&base);
                    let _ = std::fs::copy(&old, base.join("kelmis.db"));
                }
            }
        }
        let db = Arc::new(Database::open(&base.join("kelmis.db"))?);
        db.recover_interrupted_agent_runs();
        sessions::recover_on_startup(&db);
        terminal::recover_on_startup(&db);
        verify::recover_on_startup(&db);
        if let Ok(dir) = checkpoints::base_dir() {
            checkpoints::cleanup_incomplete(&dir);
        }
        let http = providers::build_http_client()?;
        if db.get_provider("opencode").is_none() {
            db.save_provider("opencode", "OpenCode", "openai", "", true)?;
        }
        let music = Arc::new(MusicPlayer::new(&db));
        Ok(Self {
            db,
            http,
            secrets: Arc::new(KeyringStore),
            agents: Arc::new(AgentManager::default()),
            music,
            preview: Mutex::new(None),
            cancels: Mutex::new(HashMap::new()),
            sessions: Arc::default(),
            terminals: Arc::default(),
            verifications: Arc::default(),
        })
    }
}

fn project_root(state: &AppState, project_id: &str) -> Result<PathBuf, String> {
    // An empty project id means "whatever workspace is active" — older callers pass "" and expect that.
    let id = if project_id.trim().is_empty() {
        state.db.get_setting("active_project").unwrap_or_default()
    } else {
        project_id.trim().to_string()
    };
    let project = state.db.get_project(&id).ok_or_else(|| "Select a workspace project first.".to_string())?;
    validate_workspace(&project.path)
}

fn harness_overrides(db: &Database) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for h in [AgentHarness::OpenCode, AgentHarness::Claude, AgentHarness::Codex] {
        if let Some(p) = db.get_setting(&format!("harness_path_{}", h.id())) {
            if !p.trim().is_empty() {
                map.insert(h.id().to_string(), p);
            }
        }
    }
    map
}

fn provider_info(state: &AppState, p: Provider) -> ProviderInfo {
    // has_key is just a boolean. The actual key never leaves the Secret Service (or env override).
    let has_key = state.secrets.get(&format!("provider:{}", p.id)).ok().flatten().map(|k| !k.trim().is_empty()).unwrap_or(false);
    let models = state.db.provider_models(&p.id);
    ProviderInfo { id: p.id, name: p.name, kind: p.kind, base_url: p.base_url, enabled: p.enabled, builtin: p.builtin, requires_key: p.requires_key, has_key, models }
}

fn mcp_info(state: &AppState, server: McpServer) -> McpServerInfo {
    let mut tools = state.db.mcp_tools(&server.id);
    for t in &mut tools {
        t.allowed = mcp::tool_permission(&state.db, &server.id, &t.name, "application", "").0;
    }
    let has_token = state.secrets.get(&format!("mcp:{}", server.id)).ok().flatten().map(|t| !t.trim().is_empty()).unwrap_or(false);
    let curated = mcp::curated_servers().iter().any(|c| c.id == server.id);
    McpServerInfo { server, tools, has_token, curated }
}

fn mcp_token(state: &AppState, id: &str) -> String {
    state.secrets.get(&format!("mcp:{id}")).ok().flatten().unwrap_or_default()
}

fn list_mcp_infos(state: &AppState) -> Vec<McpServerInfo> {
    state.db.list_mcp_servers().into_iter().map(|s| mcp_info(state, s)).collect()
}

#[derive(Serialize)]
struct Bootstrap {
    projects: Vec<Project>,
    active_project: Option<String>,
    providers: Vec<ProviderInfo>,
    default_provider: String,
    default_model: String,
    conversations: Vec<ConversationSummary>,
    memories_count: usize,
    mcp_servers: Vec<McpServerInfo>,
    agent_runs: Vec<AgentRun>,
    music: MusicState,
    harnesses: Vec<HarnessInfo>,
    harness_paths: HashMap<String, String>,
}

#[tauri::command]
async fn get_bootstrap(state: State<'_, AppState>) -> Result<Bootstrap, String> {
    // One call at startup so the frontend doesn't have to fire a dozen invokes before first paint.
    let projects = state.db.list_projects();
    let active_project = state
        .db
        .get_setting("active_project")
        .filter(|id| projects.iter().any(|p| &p.id == id))
        .or_else(|| projects.first().map(|p| p.id.clone()));
    let providers: Vec<ProviderInfo> = state.db.list_providers().into_iter().map(|p| provider_info(&state, p)).collect();
    let enabled: Vec<&ProviderInfo> = providers.iter().filter(|p| p.enabled).collect();
    let stored_provider = state.db.get_setting("default_provider");
    let default_provider = stored_provider
        .clone()
        .filter(|id| enabled.iter().any(|p| &p.id == id))
        .or_else(|| enabled.first().map(|p| p.id.clone()))
        .unwrap_or_else(|| "openai".into());
    // Keep the saved model (which may be a custom id) only while its provider is still the
    // default; if the provider was removed or disabled, fall back to that provider's first model.
    let provider_changed = stored_provider.as_deref() != Some(default_provider.as_str());
    let default_model = state
        .db
        .get_setting("default_model")
        .filter(|m| !m.trim().is_empty() && !provider_changed)
        .or_else(|| providers.iter().find(|p| p.id == default_provider).and_then(|p| p.models.first().cloned()))
        .unwrap_or_default();
    let conversations = state.db.list_conversations();
    let memories_count = state.db.list_memories().len();
    let mcp_servers = list_mcp_infos(&state);
    let agent_runs = state.db.list_agent_runs(60);
    let music = state.music.state(&state.db);
    let harness_paths = harness_overrides(&state.db);
    let overrides = harness_paths.clone();
    let harnesses = tokio::task::spawn_blocking(move || agents::detect_harnesses(&overrides))
        .await
        .map_err(|e| format!("Could not detect agent harnesses: {e}"))?;
    Ok(Bootstrap {
        projects,
        active_project,
        providers,
        default_provider,
        default_model,
        conversations,
        memories_count,
        mcp_servers,
        agent_runs,
        music,
        harnesses,
        harness_paths,
    })
}

// projects (workspaces)

#[tauri::command]
fn list_projects(state: State<'_, AppState>) -> Vec<Project> {
    state.db.list_projects()
}

#[tauri::command]
fn add_project(state: State<'_, AppState>, path: String) -> Result<Project, String> {
    let root = validate_workspace(&path)?;
    let name = root.file_name().and_then(|n| n.to_str()).unwrap_or("Workspace").to_string();
    let id = uuid::Uuid::new_v4().to_string();
    let project = state.db.add_project(&id, &name, &root.to_string_lossy())?;
    if state.db.get_setting("active_project").is_none() {
        state.db.set_setting("active_project", &project.id);
    }
    Ok(project)
}

#[tauri::command]
fn remove_project(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.db.remove_project(&id);
    if state.db.get_setting("active_project").is_none() {
        if let Some(first) = state.db.list_projects().first() {
            state.db.set_setting("active_project", &first.id);
        }
    }
    Ok(())
}

#[tauri::command]
fn set_active_project(state: State<'_, AppState>, id: String) -> Result<(), String> {
    if state.db.get_project(&id).is_none() {
        return Err("That project no longer exists.".into());
    }
    state.db.set_setting("active_project", &id);
    Ok(())
}

// providers & settings

#[tauri::command]
fn list_providers(state: State<'_, AppState>) -> Vec<ProviderInfo> {
    state.db.list_providers().into_iter().map(|p| provider_info(&state, p)).collect()
}

#[derive(Deserialize)]
struct SaveProviderInput {
    id: Option<String>,
    name: String,
    kind: String,
    base_url: String,
    enabled: bool,
}

#[tauri::command]
fn save_provider(state: State<'_, AppState>, input: SaveProviderInput) -> Result<ProviderInfo, String> {
    let name = input.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 60 {
        return Err("Provider name must be between 1 and 60 characters.".into());
    }
    if providers::provider_kind(&input.kind).is_err() {
        return Err("Provider type must be openai, anthropic or gemini.".into());
    }
    let base_url = validate_base_url(&input.base_url)?;
    let id = input.id.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let saved = state.db.save_provider(&id, &name, &input.kind, &base_url, input.enabled)?;
    Ok(provider_info(&state, saved))
}

#[tauri::command]
fn delete_provider(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.db.delete_provider(&id)?;
    let _ = state.secrets.delete(&format!("provider:{id}"));
    if state.db.get_setting("default_provider").as_deref() == Some(id.as_str()) {
        let next = state.db.list_providers().into_iter().find(|p| p.enabled).map(|p| p.id).unwrap_or_default();
        state.db.set_setting("default_provider", &next);
        state.db.set_setting("default_model", "");
    }
    Ok(())
}

#[tauri::command]
// Keys go straight into the OS keyring. Never SQLite, never logs, never an error string the UI can see.
fn set_api_key(state: State<'_, AppState>, provider_id: String, key: String) -> Result<ProviderInfo, String> {
    let provider = state.db.get_provider(&provider_id).ok_or_else(|| "Provider not found.".to_string())?;
    let key = key.trim();
    if key.is_empty() {
        return Err("API key cannot be empty.".into());
    }
    state.secrets.set(&format!("provider:{provider_id}"), key)?;
    Ok(provider_info(&state, provider))
}

#[tauri::command]
fn delete_api_key(state: State<'_, AppState>, provider_id: String) -> Result<ProviderInfo, String> {
    let provider = state.db.get_provider(&provider_id).ok_or_else(|| "Provider not found.".to_string())?;
    state.secrets.delete(&format!("provider:{provider_id}"))?;
    Ok(provider_info(&state, provider))
}

#[tauri::command]
async fn fetch_models(state: State<'_, AppState>, provider_id: String) -> Result<ProviderInfo, String> {
    let provider = state.db.get_provider(&provider_id).ok_or_else(|| "Provider not found.".to_string())?;
    if provider.id == "opencode" {
        let models = opencode_models(state.clone()).await?;
        state.db.replace_provider_models(&provider_id, &models);
        return Ok(provider_info(&state, provider));
    }
    let key = state.secrets.get(&format!("provider:{provider_id}"))?.unwrap_or_default();
    let models = providers::fetch_models(&state.http, &provider, &key).await?;
    state.db.replace_provider_models(&provider_id, &models);
    Ok(provider_info(&state, provider))
}

#[tauri::command]
fn set_default_model(state: State<'_, AppState>, provider_id: String, model: String) -> Result<(), String> {
    let model = model.trim();
    if model.is_empty() {
        return Err("Choose a model first.".into());
    }
    if state.db.get_provider(&provider_id).is_none() {
        return Err("Provider not found.".into());
    }
    state.db.add_provider_model(&provider_id, model);
    state.db.set_setting("default_provider", &provider_id);
    state.db.set_setting("default_model", model);
    Ok(())
}

#[tauri::command]
async fn detect_harnesses_cmd(state: State<'_, AppState>) -> Result<Vec<HarnessInfo>, String> {
    let overrides = harness_overrides(&state.db);
    tokio::task::spawn_blocking(move || agents::detect_harnesses(&overrides))
        .await
        .map_err(|e| format!("Could not detect agent harnesses: {e}"))
}

#[tauri::command]
async fn set_harness_path(state: State<'_, AppState>, harness: String, path: String) -> Result<Vec<HarnessInfo>, String> {
    let h = AgentHarness::from_id(&harness).ok_or_else(|| "Unknown harness.".to_string())?;
    let key = format!("harness_path_{}", h.id());
    let trimmed = path.trim();
    if trimmed.is_empty() {
        state.db.set_setting(&key, "");
    } else {
        let p = PathBuf::from(trimmed);
        if !p.is_file() {
            return Err("That executable path does not exist.".into());
        }
        if !agents::is_executable_file(&p) {
            return Err("That file is not executable. Run chmod +x on it or choose the real binary.".into());
        }
        state.db.set_setting(&key, trimmed);
    }
    let overrides = harness_overrides(&state.db);
    tokio::task::spawn_blocking(move || agents::detect_harnesses(&overrides))
        .await
        .map_err(|e| format!("Could not detect agent harnesses: {e}"))
}

#[tauri::command]
async fn opencode_models(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let overrides = harness_overrides(&state.db);
    let Some(bin) = agents::resolve_executable(AgentHarness::OpenCode, overrides.get("opencode").map(String::as_str)) else {
        return Ok(vec![]);
    };
    let run = tokio::process::Command::new(bin).args(["models", "--standalone"]).stdin(std::process::Stdio::null()).kill_on_drop(true).output();
    let out = tokio::time::timeout(std::time::Duration::from_secs(30), run)
        .await
        .map_err(|_| "OpenCode took too long to list models.")?
        .map_err(|e| format!("Could not list OpenCode models: {e}"))?;
    // only keep "provider/model" lines, anything else is chatter
    Ok(String::from_utf8_lossy(&out.stdout).lines().map(str::trim).filter(|l| l.contains('/') && !l.contains(' ')).map(String::from).collect())
}

// chat through the opencode CLI. "plan" agent = it can look but not touch, chat shouldn't edit your files
#[allow(clippy::too_many_arguments)]
async fn opencode_chat(state: &AppState, root: &Path, model: &str, system: &str, history: &[ChatMessage], cancel: Arc<AtomicBool>, on_delta: &mut (dyn FnMut(&str) + Send), on_activity: &mut (dyn FnMut(usize, &agents::AgentEvent) + Send)) -> Result<providers::StreamOutcome, String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let overrides = harness_overrides(&state.db);
    let bin = agents::resolve_executable(AgentHarness::OpenCode, overrides.get("opencode").map(String::as_str)).ok_or("OpenCode is not installed.")?;
    let mut prompt = system.to_string();
    for m in history {
        prompt.push_str(&format!("\n\n{}: {}", m.role, m.content));
    }
    let mut child = tokio::process::Command::new(bin)
        .args(["run", "--format", "json", "--thinking", "--standalone", "--agent", "plan", "--model", model])
        .current_dir(root)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Could not start OpenCode: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("No stdin for OpenCode.")?;
    stdin.write_all(prompt.as_bytes()).await.map_err(|e| e.to_string())?;
    drop(stdin);
    let mut lines = tokio::io::BufReader::new(child.stdout.take().ok_or("No output from OpenCode.")?).lines();
    let (mut content, mut error) = (String::new(), String::new());
    let mut activity_index = 0usize;
    while !cancel.load(Ordering::Relaxed) {
        // wake up now and then so the stop button works even while it's thinking
        let Ok(line) = tokio::time::timeout(std::time::Duration::from_millis(200), lines.next_line()).await else { continue };
        let Some(line) = line.map_err(|e| e.to_string())? else { break };
        for ev in agents::parse_agent_line(AgentHarness::OpenCode, &line) {
            match ev.kind {
                agents::AgentEventKind::Output => {
                    content.push_str(&ev.text);
                    on_delta(&ev.text);
                }
                agents::AgentEventKind::Info => {}
                agents::AgentEventKind::Error => {
                    error = ev.text.clone();
                    let idx = activity_index;
                    activity_index += 1;
                    on_activity(idx, &ev);
                }
                _ => {
                    let idx = activity_index;
                    activity_index += 1;
                    on_activity(idx, &ev);
                }
            }
        }
    }
    let cancelled = cancel.load(Ordering::Relaxed);
    if content.is_empty() && !error.is_empty() && !cancelled {
        return Err(error);
    }
    Ok(providers::StreamOutcome { content, cancelled })
}

// chat & conversations

#[derive(Clone, Serialize)]
struct AiDelta {
    request_id: String,
    channel: String,
    delta: String,
}

#[derive(Clone, Serialize)]
struct AiActivity {
    request_id: String,
    channel: String,
    index: usize,
    event: agents::AgentEvent,
}

#[derive(Clone, Serialize)]
struct AiDone {
    request_id: String,
    channel: String,
    cancelled: bool,
    content: String,
    message: Option<Message>,
}

#[derive(Clone, Serialize)]
struct AiError {
    request_id: String,
    channel: String,
    error: String,
}

#[derive(Deserialize)]
struct ChatRequest {
    request_id: String,
    conversation_id: String,
    provider_id: String,
    model: String,
    content: String,
    project_id: Option<String>,
}

#[derive(Serialize)]
struct ConversationDetail {
    conversation: Conversation,
    messages: Vec<Message>,
}

fn build_chat_system(db: &Database, project_id: &str) -> String {
    let mut s = String::from("You are Kelmis, a precise and helpful AI assistant inside a Linux developer workspace. Use Markdown for code blocks and structure. Be concise unless the user asks for depth.");
    if let Some(p) = db.get_project(project_id) {
        s.push_str(&format!("\n\nActive workspace: {} ({})", p.name, p.path));
    }
    let pinned: Vec<Memory> = db.list_memories().into_iter().filter(|m| m.pinned).take(15).collect();
    if !pinned.is_empty() {
        s.push_str("\n\nPinned user memories (use when relevant):\n");
        for m in pinned {
            let text: String = m.text.chars().take(300).collect();
            s.push_str(&format!("- [{}] {}\n", m.category, text.replace('\n', " ")));
        }
    }
    s
}

/// Upper bound on the conversation history (in characters) sent to a provider per request.
const MAX_HISTORY_CHARS: usize = 240_000;

#[tauri::command]
async fn send_chat(app: AppHandle, state: State<'_, AppState>, request: ChatRequest) -> Result<(), String> {
    let content = request.content.trim().to_string();
    if content.is_empty() {
        return Err("Type a message first.".into());
    }
    if content.chars().count() > 60_000 {
        return Err("That message is too long (limit 60,000 characters).".into());
    }
    let conversation = state.db.get_conversation(&request.conversation_id).ok_or_else(|| "Conversation not found.".to_string())?;
    let provider = state.db.get_provider(&request.provider_id).ok_or_else(|| "Provider not found.".to_string())?;
    if !provider.enabled {
        return Err(format!("{} is disabled. Enable it in Settings.", provider.name));
    }
    let model = request.model.trim().to_string();
    if model.is_empty() {
        return Err("Choose a model first.".into());
    }
    let api_key = state.secrets.get(&format!("provider:{}", provider.id))?.unwrap_or_default();
    if provider.requires_key && api_key.trim().is_empty() {
        return Err(format!("Add an API key for {} in Settings first.", provider.name));
    }
    if provider.id != "opencode" && provider.base_url.trim().is_empty() {
        return Err(format!("Set a base URL for {} in Settings first.", provider.name));
    }

    // Persist the user message first, so if the provider call fails the message isn't gone for no reason.
    // New conversations get auto-titled from the first line of the first message (lowkey the best we can do without another LLM call).
    state.db.add_message(&conversation.id, "user", &content, &provider.id, &model);
    if conversation.title.trim().is_empty() || conversation.title == "New chat" {
        let first_line = content.lines().next().unwrap_or("").trim();
        let title: String = first_line.chars().take(60).collect();
        state.db.rename_conversation(&conversation.id, if title.is_empty() { "New chat" } else { &title });
    }
    let project_id = if !conversation.project_id.is_empty() {
        conversation.project_id.clone()
    } else {
        request.project_id.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| state.db.get_setting("active_project").unwrap_or_default())
    };
    let system = build_chat_system(&state.db, &project_id);
    let mut history: Vec<ChatMessage> = state
        .db
        .list_messages(&conversation.id)
        .into_iter()
        .rev()
        .take(40)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|m| ChatMessage { role: if m.role == "assistant" { "assistant".into() } else { "user".into() }, content: m.content })
        .collect();
    // Bound the total prompt size so long conversations never exceed provider limits.
    let mut total_chars: usize = history.iter().map(|m| m.content.chars().count()).sum();
    while history.len() > 1 && total_chars > MAX_HISTORY_CHARS {
        total_chars -= history.remove(0).content.chars().count();
    }

    let cancel = Arc::new(AtomicBool::new(false));
    state.cancels.lock().unwrap().insert(request.request_id.clone(), cancel.clone());
    let channel = "chat".to_string();
    let request_id = request.request_id.clone();
    let app_for_delta = app.clone();
    let rid_for_delta = request_id.clone();
    let ch_for_delta = channel.clone();
    let mut on_delta = move |delta: &str| {
        let _ = app_for_delta.emit("ai-delta", AiDelta { request_id: rid_for_delta.clone(), channel: ch_for_delta.clone(), delta: delta.to_string() });
    };
    let activity: Arc<std::sync::Mutex<Vec<agents::AgentEvent>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
    let act_for_emit = activity.clone();
    let app_for_activity = app.clone();
    let rid_for_activity = request_id.clone();
    let ch_for_activity = channel.clone();
    let mut on_activity = move |index: usize, ev: &agents::AgentEvent| {
        {
            let mut list = act_for_emit.lock().unwrap();
            if index < list.len() {
                list[index] = ev.clone();
            } else if index == list.len() {
                list.push(ev.clone());
            }
        }
        let _ = app_for_activity.emit(
            "ai-activity",
            AiActivity { request_id: rid_for_activity.clone(), channel: ch_for_activity.clone(), index, event: ev.clone() },
        );
    };

    let result = if provider.id == "opencode" {
        let root = project_root(&state, &project_id)?;
        opencode_chat(&state, &root, &model, &system, &history, cancel, &mut on_delta, &mut on_activity).await
    } else {
        providers::stream_chat(&state.http, &provider, &api_key, &model, &system, &history, cancel, &mut on_delta, &mut on_activity).await
    };
    state.cancels.lock().unwrap().remove(&request_id);

    match result {
        Ok(outcome) => {
            let activity_items = activity.lock().unwrap().clone();
            let saved = if outcome.content.trim().is_empty() {
                None
            } else {
                Some(state.db.add_message_with_activity(&conversation.id, "assistant", &outcome.content, &provider.id, &model, &activity_items))
            };
            if !outcome.content.is_empty() {
                telemetry::record_metric(&state.db, "chat_response_chars", outcome.content.chars().count() as f64, "chars", "chat", "counter", &provider.id, "", "", "");
            }
            let _ = app.emit("ai-done", AiDone { request_id, channel, cancelled: outcome.cancelled, content: outcome.content, message: saved });
        }
        Err(e) => {
            let _ = app.emit("ai-error", AiError { request_id, channel, error: e });
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct AiCompleteRequest {
    request_id: String,
    channel: Option<String>,
    provider_id: String,
    model: String,
    system: String,
    prompt: String,
}

#[tauri::command]
// Same streaming machinery as chat, but nothing gets persisted — this is for side panels (git review, explain, ...).
async fn ai_complete(app: AppHandle, state: State<'_, AppState>, request: AiCompleteRequest) -> Result<(), String> {
    let prompt = request.prompt.trim().to_string();
    if prompt.is_empty() {
        return Err("Nothing to send to the model.".into());
    }
    if prompt.chars().count() > 300_000 {
        return Err("The request is too large to send to the model (limit 300,000 characters).".into());
    }
    if request.system.chars().count() > 100_000 {
        return Err("The system prompt is too long (limit 100,000 characters).".into());
    }
    let provider = state.db.get_provider(&request.provider_id).ok_or_else(|| "Provider not found.".to_string())?;
    if !provider.enabled {
        return Err(format!("{} is disabled. Enable it in Settings.", provider.name));
    }
    let model = request.model.trim().to_string();
    if model.is_empty() {
        return Err("Choose a model first.".into());
    }
    let api_key = state.secrets.get(&format!("provider:{}", provider.id))?.unwrap_or_default();
    if provider.requires_key && api_key.trim().is_empty() {
        return Err(format!("Add an API key for {} in Settings first.", provider.name));
    }
    let channel = request.channel.unwrap_or_else(|| "review".into());
    let cancel = Arc::new(AtomicBool::new(false));
    state.cancels.lock().unwrap().insert(request.request_id.clone(), cancel.clone());
    let request_id = request.request_id.clone();
    let app_for_delta = app.clone();
    let rid_for_delta = request_id.clone();
    let ch_for_delta = channel.clone();
    let mut on_delta = move |delta: &str| {
        let _ = app_for_delta.emit("ai-delta", AiDelta { request_id: rid_for_delta.clone(), channel: ch_for_delta.clone(), delta: delta.to_string() });
    };
    let history = vec![ChatMessage { role: "user".into(), content: prompt }];
    let mut on_activity = |_: usize, _: &agents::AgentEvent| {};
    let result = providers::stream_chat(&state.http, &provider, &api_key, &model, &request.system, &history, cancel, &mut on_delta, &mut on_activity).await;
    state.cancels.lock().unwrap().remove(&request_id);
    match result {
        Ok(outcome) => {
            let _ = app.emit("ai-done", AiDone { request_id, channel, cancelled: outcome.cancelled, content: outcome.content, message: None });
        }
        Err(e) => {
            let _ = app.emit("ai-error", AiError { request_id, channel, error: e });
        }
    }
    Ok(())
}

#[tauri::command]
fn stop_generation(state: State<'_, AppState>, request_id: String) -> bool {
    state
        .cancels
        .lock()
        .unwrap()
        .get(&request_id)
        .map(|flag| {
            flag.store(true, Ordering::Relaxed);
            true
        })
        .unwrap_or(false)
}

#[tauri::command]
fn list_conversations(state: State<'_, AppState>) -> Vec<ConversationSummary> {
    state.db.list_conversations()
}

#[tauri::command]
fn create_conversation(state: State<'_, AppState>, title: Option<String>, project_id: Option<String>) -> Conversation {
    let id = uuid::Uuid::new_v4().to_string();
    let title = title.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| "New chat".into());
    let project = project_id.unwrap_or_else(|| state.db.get_setting("active_project").unwrap_or_default());
    state.db.create_conversation(&id, &title, &project)
}

#[tauri::command]
fn get_conversation(state: State<'_, AppState>, id: String) -> Result<ConversationDetail, String> {
    let conversation = state.db.get_conversation(&id).ok_or_else(|| "Conversation not found.".to_string())?;
    let messages = state.db.list_messages(&id);
    Ok(ConversationDetail { conversation, messages })
}

#[tauri::command]
fn rename_conversation(state: State<'_, AppState>, id: String, title: String) -> Result<(), String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("Title cannot be empty.".into());
    }
    state.db.rename_conversation(&id, &title.chars().take(120).collect::<String>());
    Ok(())
}

#[tauri::command]
fn delete_conversation(state: State<'_, AppState>, id: String) {
    state.db.delete_conversation(&id);
}

// MCP marketplace

#[tauri::command]
fn mcp_curated() -> Vec<McpCurated> {
    mcp::curated_servers()
}

#[tauri::command]
fn list_mcp_servers(state: State<'_, AppState>) -> Vec<McpServerInfo> {
    list_mcp_infos(&state)
}

/// Env vars for a STDIO MCP server are kept in the OS keyring; only key names live in the manifest.
fn mcp_env(state: &AppState, server: &McpServer) -> HashMap<String, String> {
    let mut env = HashMap::new();
    let manifest: serde_json::Value = serde_json::from_str(&server.manifest_json).unwrap_or(serde_json::Value::Null);
    if let Some(keys) = manifest.get("env_keys").and_then(|k| k.as_array()) {
        for key in keys.iter().filter_map(|k| k.as_str()) {
            if let Ok(Some(val)) = state.secrets.get(&format!("mcp:{}:env:{}", server.id, key)) {
                env.insert(key.to_string(), val);
            }
        }
    }
    env
}

// Status is a plain string: "connected", or "error: <reason>" so the UI can show it without a second field.
async fn connect_server(state: &AppState, mut server: McpServer) -> McpServerInfo {
    let token = mcp_token(state, &server.id);
    server.status = "connecting".into();
    server.updated = now_ms();
    state.db.save_mcp_server(&server);
    let listed = if server.transport == "stdio" {
        let args = mcp::parse_args_json(&server.args_json);
        let env = mcp_env(state, &server);
        mcp::connect_and_list_stdio(&server.command, &args, &env, &server.id).await
    } else {
        mcp::connect_and_list(&server.url, &token, &server.id).await
    };
    match listed {
        Ok(tools) => {
            state.db.save_mcp_tools(&server.id, &tools);
            server.enabled = true;
            server.status = "connected".into();
            server.updated = now_ms();
            state.db.save_mcp_server(&server);
        }
        Err(e) => {
            server.enabled = false;
            let short: String = redact_secrets(&e).chars().take(220).collect();
            server.status = format!("error: {short}");
            server.updated = now_ms();
            state.db.save_mcp_server(&server);
        }
    }
    mcp_info(state, server)
}

#[tauri::command]
// One-tap install from the curated marketplace list. Re-installing keeps the original created timestamp.
async fn install_mcp_server(state: State<'_, AppState>, id: String, token: Option<String>) -> Result<McpServerInfo, String> {
    let curated = mcp::curated_servers().into_iter().find(|c| c.id == id).ok_or_else(|| "Unknown marketplace server.".to_string())?;
    if let Some(t) = token.as_ref().map(|t| t.trim()).filter(|t| !t.is_empty()) {
        state.secrets.set(&format!("mcp:{id}"), t)?;
    }
    let effective_token = mcp_token(&state, &id);
    let now = now_ms();
    let existing = state.db.get_mcp_server(&id);
    let mut server = McpServer {
        id: curated.id.clone(),
        name: curated.name.clone(),
        description: curated.description.clone(),
        source: "curated".into(),
        url: curated.url.clone(),
        transport: "streamable-http".into(),
        publisher: curated.publisher.clone(),
        version: curated.version.clone(),
        auth: curated.auth.clone(),
        enabled: false,
        status: "installed".into(),
        command: "".into(),
        args_json: "[]".into(),
        env_json: "{}".into(),
        checksum: "".into(),
        manifest_json: "{}".into(),
        created: existing.as_ref().map(|s| s.created).unwrap_or(now),
        updated: now,
    };
    if curated.auth == "required" && effective_token.trim().is_empty() {
        server.status = "needs_token".into();
        state.db.save_mcp_server(&server);
        return Ok(mcp_info(&state, server));
    }
    Ok(connect_server(&state, server).await)
}

#[derive(Deserialize)]
struct CustomMcpInput {
    name: String,
    url: String,
    description: Option<String>,
    token: Option<String>,
}

#[tauri::command]
async fn add_custom_mcp(state: State<'_, AppState>, input: CustomMcpInput) -> Result<McpServerInfo, String> {
    let name = input.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 60 {
        return Err("Server name must be between 1 and 60 characters.".into());
    }
    let url = validate_mcp_url(&input.url)?;
    let base_id = slugify(&name);
    let mut id = base_id.clone();
    let mut n = 2;
    // Slug collisions get -2, -3, ... so two custom servers with the same name don't clobber each other.
    while state.db.get_mcp_server(&id).is_some() {
        id = format!("{base_id}-{n}");
        n += 1;
    }
    let token = input.token.unwrap_or_default();
    let token = token.trim();
    if !token.is_empty() {
        state.secrets.set(&format!("mcp:{id}"), token)?;
    }
    let now = now_ms();
    let server = McpServer {
        id,
        name,
        description: input.description.unwrap_or_default().trim().chars().take(300).collect(),
        source: "custom".into(),
        url,
        transport: "streamable-http".into(),
        publisher: "Custom".into(),
        version: "custom".into(),
        auth: if token.is_empty() { "none".into() } else { "required".into() },
        enabled: false,
        status: "installed".into(),
        command: "".into(),
        args_json: "[]".into(),
        env_json: "{}".into(),
        checksum: "".into(),
        manifest_json: "{}".into(),
        created: now,
        updated: now,
    };
    state.db.save_mcp_server(&server);
    Ok(connect_server(&state, server).await)
}

#[tauri::command]
async fn connect_mcp_server(state: State<'_, AppState>, id: String) -> Result<McpServerInfo, String> {
    let server = state.db.get_mcp_server(&id).ok_or_else(|| "MCP server not found.".to_string())?;
    Ok(connect_server(&state, server).await)
}

#[tauri::command]
async fn set_mcp_enabled(state: State<'_, AppState>, id: String, enabled: bool) -> Result<McpServerInfo, String> {
    let mut server = state.db.get_mcp_server(&id).ok_or_else(|| "MCP server not found.".to_string())?;
    if enabled {
        return Ok(connect_server(&state, server).await);
    }
    server.enabled = false;
    if server.status == "connected" {
        server.status = "disabled".into();
    }
    server.updated = now_ms();
    state.db.save_mcp_server(&server);
    Ok(mcp_info(&state, server))
}

#[tauri::command]
async fn set_mcp_token(state: State<'_, AppState>, id: String, token: String) -> Result<McpServerInfo, String> {
    let mut server = state.db.get_mcp_server(&id).ok_or_else(|| "MCP server not found.".to_string())?;
    let token = token.trim();
    if token.is_empty() {
        state.secrets.delete(&format!("mcp:{id}"))?;
        if server.auth == "required" {
            server.status = "needs_token".into();
            server.enabled = false;
            server.updated = now_ms();
            state.db.save_mcp_server(&server);
        }
        return Ok(mcp_info(&state, server));
    }
    state.secrets.set(&format!("mcp:{id}"), token)?;
    Ok(connect_server(&state, server).await)
}

#[tauri::command]
fn remove_mcp_server(state: State<'_, AppState>, id: String) {
    state.db.remove_mcp_server(&id);
    let _ = state.secrets.delete(&format!("mcp:{id}"));
}

#[tauri::command]
async fn call_mcp_tool(state: State<'_, AppState>, server_id: String, tool_name: String, arguments: String) -> Result<String, String> {
    let server = state.db.get_mcp_server(&server_id).ok_or_else(|| "MCP server not found.".to_string())?;
    if server.status != "connected" {
        return Err("Connect the MCP server before calling its tools.".into());
    }
    let args_text = arguments.trim();
    let args: serde_json::Value = if args_text.is_empty() {
        serde_json::json!({})
    } else {
        serde_json::from_str(args_text).map_err(|_| "Arguments must be valid JSON (for example {\"query\":\"rust\"}).".to_string())?
    };
    if !args.is_object() {
        return Err("Arguments must be a JSON object.".into());
    }
    let (allowed, requires_approval) = mcp::tool_permission(&state.db, &server_id, &tool_name, "application", "");
    if !allowed {
        mcp::log_audit(&state.db, &server_id, &tool_name, "tool_call", "denied", "tool disabled by permission", 0);
        return Err("This tool is disabled by its MCP permission settings.".into());
    }
    if requires_approval {
        let input = approvals::ApprovalInput {
            action: "mcp_tool".into(),
            session_id: String::new(),
            project_id: String::new(),
            executable: String::new(),
            args: vec![server_id.clone(), tool_name.clone()],
            cwd: String::new(),
            target_paths: vec![],
            permissions: vec![format!("mcp:{}:{}", server_id, tool_name)],
            params: args.clone(),
            explanation: format!("Call MCP tool {}/{}", server_id, tool_name),
            ttl_ms: None,
        };
        if !approvals::has_approved_action(&state.db, &input) {
            let approval = approvals::create(&state.db, input)?;
            mcp::log_audit(&state.db, &server_id, &tool_name, "tool_call", "pending_approval", "waiting for user approval", 0);
            return Err(format!("APPROVAL_REQUIRED:{}", approval.id));
        }
    }
    let started = std::time::Instant::now();
    let result = if server.transport == "stdio" {
        let args_list = mcp::parse_args_json(&server.args_json);
        let env = mcp_env(&state, &server);
        mcp::call_stdio_tool(&server.command, &args_list, &env, &tool_name, args).await
    } else {
        let token = mcp_token(&state, &server_id);
        mcp::call_remote_tool(&server.url, &token, &tool_name, args).await
    };
    let elapsed = started.elapsed().as_millis() as i64;
    let outcome = if result.is_ok() { "ok" } else { "error" };
    mcp::log_audit(&state.db, &server_id, &tool_name, "tool_call", outcome, &result.clone().err().unwrap_or_default(), elapsed);
    result
}

#[tauri::command]
fn apply_mcp_to_opencode(state: State<'_, AppState>) -> Result<McpApplyResult, String> {
    let servers: Vec<(McpServer, Option<String>)> = state.db.list_mcp_servers().into_iter().map(|s| {
        let token = state.secrets.get(&format!("mcp:{}", s.id)).ok().flatten();
        (s, token)
    }).collect();
    mcp::apply_to_opencode(&servers)
}

// git

#[derive(Serialize)]
struct GitInfo {
    is_repo: bool,
    branch: String,
    root: String,
    head: String,
    merging: bool,
    conflicts: Vec<String>,
    stash_count: usize,
}

#[tauri::command]
async fn git_info(state: State<'_, AppState>, project_id: String) -> Result<GitInfo, String> {
    let root = project_root(&state, &project_id)?;
    tokio::task::spawn_blocking(move || {
        let svc = GitService::new(&root);
        let is_repo = svc.is_repo();
        let branch = if is_repo { svc.current_branch() } else { String::new() };
        let head = if is_repo { svc.head() } else { String::new() };
        let merging = is_repo && svc.merging();
        let conflicts = if merging { svc.conflicts() } else { Vec::new() };
        let stash_count = if is_repo { svc.stash_count() } else { 0 };
        GitInfo { is_repo, branch, root: root.to_string_lossy().to_string(), head, merging, conflicts, stash_count }
    })
    .await
    .map_err(|e| format!("Git task failed: {e}"))
}

#[tauri::command]
async fn git_log(state: State<'_, AppState>, project_id: String, limit: Option<u32>) -> Result<Vec<GitCommit>, String> {
    let root = project_root(&state, &project_id)?;
    let limit = limit.unwrap_or(100);
    tokio::task::spawn_blocking(move || GitService::new(&root).log(limit))
        .await
        .map_err(|e| format!("Git task failed: {e}"))?
}

#[tauri::command]
async fn git_show(state: State<'_, AppState>, project_id: String, sha: String) -> Result<CommitDetail, String> {
    let root = project_root(&state, &project_id)?;
    tokio::task::spawn_blocking(move || GitService::new(&root).show(&sha))
        .await
        .map_err(|e| format!("Git task failed: {e}"))?
}

#[tauri::command]
async fn git_working_diff(state: State<'_, AppState>, project_id: String) -> Result<Vec<DiffFile>, String> {
    let root = project_root(&state, &project_id)?;
    tokio::task::spawn_blocking(move || GitService::new(&root).working_diff())
        .await
        .map_err(|e| format!("Git task failed: {e}"))?
}

#[tauri::command]
async fn git_review_context(state: State<'_, AppState>, project_id: String, sha: String, file_path: Option<String>, hunk_index: Option<usize>) -> Result<String, String> {
    let root = project_root(&state, &project_id)?;
    tokio::task::spawn_blocking(move || {
        let svc = GitService::new(&root);
        // sha == "WORKING" means uncommitted changes; anything else is a commit id.
        let (header, mut files): (String, Vec<DiffFile>) = if sha == "WORKING" {
            ("Uncommitted changes in the workspace".to_string(), svc.working_diff()?)
        } else {
            let detail = svc.show(&sha)?;
            let mut h = format!("Commit: {}\nAuthor: {} <{}>\nDate: {}\nSubject: {}", detail.commit.sha, detail.commit.author, detail.commit.email, detail.commit.date, detail.commit.subject);
            if !detail.body.is_empty() {
                h.push_str("\n\n");
                h.push_str(&detail.body);
            }
            (h, detail.files)
        };
        if let Some(fp) = file_path.as_ref().filter(|s| !s.is_empty()) {
            files.retain(|f| f.path() == fp.as_str() || f.old_path == *fp);
        }
        if let Some(hi) = hunk_index {
            for f in &mut files {
                f.hunks = f.hunks.get(hi).cloned().into_iter().collect();
            }
        }
        if files.is_empty() {
            return Ok(format!("{header}\n\n(no matching changes)"));
        }
        let diff = format_diff_for_ai(&files, 26_000);
        Ok(format!("{header}\n\nDiff:\n{diff}"))
    })
    .await
    .map_err(|e| format!("Git task failed: {e}"))?
}

// editor & preview

#[tauri::command]
async fn list_workspace_files_cmd(state: State<'_, AppState>, project_id: String) -> Result<Vec<String>, String> {
    let root = project_root(&state, &project_id)?;
    tokio::task::spawn_blocking(move || files::list_workspace_files(&root, 3000))
        .await
        .map_err(|e| format!("File task failed: {e}"))
}

#[tauri::command]
async fn read_workspace_file_cmd(state: State<'_, AppState>, project_id: String, relative: String) -> Result<FileContent, String> {
    let root = project_root(&state, &project_id)?;
    tokio::task::spawn_blocking(move || files::read_workspace_file(&root, &relative))
        .await
        .map_err(|e| format!("File task failed: {e}"))?
}

#[tauri::command]
async fn write_workspace_file_cmd(state: State<'_, AppState>, project_id: String, relative: String, text: String, encoding: String, eol: String) -> Result<FileWriteResult, String> {
    let root = project_root(&state, &project_id)?;
    tokio::task::spawn_blocking(move || files::write_workspace_file(&root, &relative, &text, &encoding, &eol))
        .await
        .map_err(|e| format!("File task failed: {e}"))?
}

#[tauri::command]
async fn create_workspace_file_cmd(state: State<'_, AppState>, project_id: String, relative: String) -> Result<FileContent, String> {
    let root = project_root(&state, &project_id)?;
    tokio::task::spawn_blocking(move || files::create_workspace_file(&root, &relative))
        .await
        .map_err(|e| format!("File task failed: {e}"))?
}

#[tauri::command]
async fn delete_workspace_file_cmd(state: State<'_, AppState>, project_id: String, relative: String) -> Result<(), String> {
    let root = project_root(&state, &project_id)?;
    tokio::task::spawn_blocking(move || files::delete_workspace_file(&root, &relative))
        .await
        .map_err(|e| format!("File task failed: {e}"))?
}

#[tauri::command]
fn start_preview(state: State<'_, AppState>, project_id: String) -> Result<PreviewInfo, String> {
    let root = project_root(&state, &project_id)?;
    let mut guard = state.preview.lock().unwrap();
    // Same workspace already being previewed? Reuse the running server instead of bouncing the port.
    if let Some(existing) = guard.as_ref() {
        if existing.info.root == root.to_string_lossy() {
            return Ok(existing.info.clone());
        }
    }
    *guard = None;
    let server = PreviewServer::start(&root)?;
    let info = server.info.clone();
    *guard = Some(server);
    Ok(info)
}

#[tauri::command]
fn stop_preview(state: State<'_, AppState>) {
    *state.preview.lock().unwrap() = None;
}

// memory (Obsidian)

#[tauri::command]
fn list_memories(state: State<'_, AppState>) -> Vec<Memory> {
    state.db.list_memories()
}

fn validate_memory(text: &str, project: &str) -> Result<(String, String), String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("Memory text cannot be empty.".into());
    }
    if t.chars().count() > 2000 {
        return Err("Memory text is too long (limit 2,000 characters).".into());
    }
    let p = project.trim();
    if p.chars().count() > 80 {
        return Err("Project name is too long (limit 80 characters).".into());
    }
    Ok((t.to_string(), p.to_string()))
}

#[tauri::command]
fn add_memory(state: State<'_, AppState>, text: String, category: String, project: String, pinned: bool) -> Result<Memory, String> {
    let (text, project) = validate_memory(&text, &project)?;
    let category = memory::normalize_category(&category);
    Ok(state.db.add_memory(&text, &category, &project, pinned))
}

#[tauri::command]
fn update_memory(state: State<'_, AppState>, id: i64, text: String, category: String, project: String, pinned: bool) -> Result<Memory, String> {
    let (text, project) = validate_memory(&text, &project)?;
    let category = memory::normalize_category(&category);
    state.db.update_memory(id, &text, &category, &project, pinned).ok_or_else(|| "Memory not found.".to_string())
}

#[tauri::command]
fn delete_memory(state: State<'_, AppState>, id: i64) {
    state.db.delete_memory(id);
}

#[tauri::command]
fn memory_graph(state: State<'_, AppState>) -> MemoryGraph {
    memory::build_memory_graph(&state.db.list_memories())
}

#[tauri::command]
fn search_memories(state: State<'_, AppState>, query: String) -> Vec<Memory> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return state.db.list_memories();
    }
    state.db.list_memories().into_iter().filter(|m| {
        m.text.to_lowercase().contains(&q) || m.category.to_lowercase().contains(&q) || m.project.to_lowercase().contains(&q)
    }).take(100).collect()
}

#[tauri::command]
fn export_obsidian(state: State<'_, AppState>, vault_dir: String) -> Result<ObsidianExportResult, String> {
    let dir = PathBuf::from(vault_dir.trim());
    if !dir.is_dir() {
        return Err("Choose an existing folder for the Obsidian vault.".into());
    }
    let facts = state.db.list_memories();
    memory::obsidian_export(&facts, &dir)
}

#[tauri::command]
fn import_obsidian(state: State<'_, AppState>, folder: String) -> Result<ObsidianImportResult, String> {
    let dir = PathBuf::from(folder.trim());
    memory::obsidian_import(&state.db, &dir)
}

// music

#[tauri::command]
fn music_state(state: State<'_, AppState>) -> MusicState {
    state.music.state(&state.db)
}

#[tauri::command]
fn music_poll(state: State<'_, AppState>) -> MusicState {
    state.music.poll(&state.db)
}

#[tauri::command]
fn music_add_files(state: State<'_, AppState>, paths: Vec<String>) -> Result<MusicState, String> {
    music::add_music_files(&state.db, &paths)?;
    state.music.on_tracks_changed(&state.db);
    Ok(state.music.state(&state.db))
}

#[tauri::command]
fn music_add_folder(state: State<'_, AppState>, folder: String) -> Result<MusicState, String> {
    music::add_music_folder(&state.db, &folder)?;
    state.music.on_tracks_changed(&state.db);
    Ok(state.music.state(&state.db))
}

#[tauri::command]
fn music_remove_track(state: State<'_, AppState>, path: String) -> MusicState {
    let is_current = state.music.state(&state.db).current.map(|t| t.path == path).unwrap_or(false);
    if is_current {
        let _ = state.music.stop(&state.db);
    }
    state.db.remove_music_track(&path);
    state.music.on_tracks_changed(&state.db);
    state.music.state(&state.db)
}

#[tauri::command]
fn music_clear(state: State<'_, AppState>) -> MusicState {
    let _ = state.music.stop(&state.db);
    state.db.clear_music_tracks();
    state.music.on_tracks_changed(&state.db);
    state.music.state(&state.db)
}

#[tauri::command]
fn music_play(state: State<'_, AppState>, index: i64) -> Result<MusicState, String> {
    state.music.play_index(&state.db, index)
}

#[tauri::command]
fn music_toggle(state: State<'_, AppState>) -> Result<MusicState, String> {
    state.music.toggle(&state.db)
}

#[tauri::command]
fn music_stop(state: State<'_, AppState>) -> MusicState {
    state.music.stop(&state.db)
}

#[tauri::command]
fn music_next(state: State<'_, AppState>) -> Result<MusicState, String> {
    state.music.next(&state.db, 1)
}

#[tauri::command]
fn music_prev(state: State<'_, AppState>) -> Result<MusicState, String> {
    state.music.next(&state.db, -1)
}

#[tauri::command]
fn music_set_volume(state: State<'_, AppState>, volume: u8) -> MusicState {
    state.music.set_volume(&state.db, volume)
}

// agents

#[tauri::command]
async fn start_agent_run(app: AppHandle, state: State<'_, AppState>, request: AgentRunRequest) -> Result<AgentRun, String> {
    let harness = AgentHarness::from_id(&request.harness).ok_or_else(|| "Unknown agent harness.".to_string())?;
    let prompt = request.prompt.trim().to_string();
    if prompt.is_empty() {
        return Err("Write a prompt for the agent first.".into());
    }
    if prompt.chars().count() > 20_000 {
        return Err("Prompt is too long (limit 20,000 characters).".into());
    }
    let workspace = validate_workspace(&request.workspace)?;
    // Agents may only run inside a workspace that was explicitly added to Kelmis.
    let registered = state
        .db
        .list_projects()
        .iter()
        .any(|p| Path::new(&p.path).canonicalize().map(|c| c == workspace).unwrap_or(false));
    if !registered {
        return Err("Agents can only run inside a workspace added to Kelmis.".into());
    }
    let overrides = harness_overrides(&state.db);
    let executable = agents::resolve_executable(harness, overrides.get(harness.id()).map(|s| s.as_str()))
        .ok_or_else(|| format!("{} is not installed or not on PATH. Set its executable path in the Agents page.", harness.label()))?;
    let model = request.model.trim().to_string();
    agents::spawn_agent_run(app, state.db.clone(), state.agents.clone(), harness, executable, workspace, prompt, model)
}

#[tauri::command]
fn stop_agent_run(state: State<'_, AppState>, run_id: String) -> Result<(), String> {
    if let Some(pid) = state.agents.stop(&run_id) {
        agents::schedule_force_kill(pid);
    }
    Ok(())
}

#[tauri::command]
fn list_agent_runs(state: State<'_, AppState>, limit: Option<i64>) -> Vec<AgentRun> {
    state.db.list_agent_runs(limit.unwrap_or(60))
}

#[tauri::command]
fn get_agent_run(state: State<'_, AppState>, id: String) -> Option<AgentRun> {
    state.db.get_agent_run(&id)
}

#[tauri::command]
fn delete_agent_run(state: State<'_, AppState>, id: String) {
    if let Some(pid) = state.agents.stop(&id) {
        agents::schedule_force_kill(pid);
    }
    state.db.delete_agent_run(&id);
}

// terminals + tasks. these were never plugged in, the UI was talking to a wall fr

#[tauri::command]
fn terminal_list(state: State<'_, AppState>) -> Vec<terminal::TerminalInfo> {
    let mut list = terminal::list_terminals(&state.db, &state.terminals);
    list.sort_by_key(|t| t.created); // hashmap order is chaotic, panes would teleport
    list
}

#[tauri::command]
fn terminal_interrupt(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.terminals.interrupt(&id)
}

#[tauri::command]
fn terminal_start(app: AppHandle, state: State<'_, AppState>, project_id: String, rows: u16, cols: u16, agent: Option<String>) -> Result<terminal::TerminalInfo, String> {
    // agents launch directly, so no shell rc (and no fastfetch jumpscare) in the pane
    let binary = match agent.as_deref().and_then(AgentHarness::from_id) {
        Some(h) => Some(agents::resolve_executable(h, harness_overrides(&state.db).get(h.id()).map(String::as_str)).ok_or_else(|| format!("{} is not installed.", h.label()))?.to_string_lossy().into_owned()),
        None => None,
    };
    let root = project_root(&state, &project_id)?;
    terminal::start_terminal(Some(app), state.db.clone(), state.terminals.clone(), &project_id, &root, None, binary.as_deref(), Some(rows), Some(cols))
}

#[tauri::command]
fn terminal_write(state: State<'_, AppState>, id: String, data: String) -> Result<(), String> {
    state.terminals.write_input(&id, &data)
}

#[tauri::command]
fn terminal_resize(state: State<'_, AppState>, id: String, rows: u16, cols: u16) -> Result<(), String> {
    state.terminals.resize(&id, rows, cols)
}

#[tauri::command]
fn terminal_history(state: State<'_, AppState>, id: String) -> Result<Vec<u8>, String> {
    state.terminals.history(&id)
}

#[tauri::command]
fn terminal_close(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.terminals.close(&id)
}

#[tauri::command]
fn task_list(state: State<'_, AppState>, project_id: String) -> Vec<tasks::Task> {
    tasks::list_tasks(&state.db, Some(&project_id))
}

#[tauri::command]
fn task_create(state: State<'_, AppState>, input: tasks::TaskInput) -> Result<tasks::Task, String> {
    tasks::create_task(&state.db, input)
}

#[tauri::command]
fn task_delete(state: State<'_, AppState>, id: String) -> Result<(), String> {
    tasks::delete_task(&state.db, &id)
}

#[tauri::command]
async fn task_action(app: AppHandle, state: State<'_, AppState>, id: String, action: String) -> Result<(), String> {
    let task = tasks::get_task(&state.db, &id).ok_or("Task not found.")?;
    match action.as_str() {
        "queue" => tasks::queue_task(Some(&app), &state.db, &id)?,
        "pause" => tasks::pause_task(Some(&app), &state.db, &id)?,
        "resume" => tasks::resume_task(Some(&app), &state.db, &id)?,
        "retry" => tasks::retry_task(Some(&app), &state.db, &id)?,
        "cancel" => {
            if !task.session_id.is_empty() {
                sessions::stop_session(Some(&app), &state.db, &state.sessions, &task.session_id)?;
            }
            tasks::cancel_task(Some(&app), &state.db, &id)?
        }
        _ => return Err("Unknown task action.".into()),
    };
    Ok(())
}

#[tauri::command]
async fn scheduler_tick(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let db = &state.db;
    for task in tasks::list_tasks(db, None) {
        // close out tasks whose agent already dipped
        if task.status == "running" {
            let end = match sessions::get_session(db, &task.session_id).map(|s| s.state).as_deref() {
                Some("completed") => Some(("completed", "agent finished")),
                Some("failed" | "stopped" | "disconnected") | None => Some(("failed", "agent stopped or failed")),
                _ => None,
            };
            if let Some((status, why)) = end {
                tasks::set_task_status(Some(&app), db, &task.id, status, why)?;
                skills::sync_execution_status(db, &task.session_id, status);
            }
        }
        // denied or expired approvals used to leave tasks stuck forever
        if task.status == "waiting_approval" {
            let input = tasks::dispatch_approval_input(&task);
            let hash = approvals::action_hash(&input);
            let waiting = approvals::list_pending(db).iter().any(|a| a.action_hash == hash);
            if !waiting && !approvals::has_approved_action(db, &input) {
                tasks::set_task_status(Some(&app), db, &task.id, "cancelled", "approval denied or expired")?;
            }
        }
    }
    let overrides = harness_overrides(db);
    let found = |id: &str| AgentHarness::from_id(id).is_some_and(|h| agents::resolve_executable(h, overrides.get(h.id()).map(String::as_str)).is_some());
    tasks::tick_with(Some(&app), db, 3, found, |task| {
        let request = sessions::SessionRequest {
            project_id: task.project_id.clone(),
            workspace: project_root(&state, &task.project_id)?.to_string_lossy().into(),
            runtime: task.assigned_agent.clone(),
            model: String::new(),
            prompt: format!("{}\n\n{}", task.title, task.description),
            permission_profile: String::new(),
            mcp_access: String::new(),
            worktree_id: String::new(),
            branch: String::new(),
            metadata: serde_json::json!({ "task_id": task.id }),
        };
        sessions::start_session(Some(app.clone()), db.clone(), state.sessions.clone(), &overrides, request).map(|s| s.id)
    });
    Ok(())
}

#[tauri::command]
fn list_approvals(state: State<'_, AppState>) -> Vec<approvals::Approval> {
    approvals::list_pending(&state.db)
}

#[tauri::command]
fn decide_approval(state: State<'_, AppState>, id: String, approve: bool, note: String) -> Result<(), String> {
    approvals::decide(&state.db, &id, approve, "user", &note).map(|_| ())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let state = AppState::new().expect("failed to initialise Kelmis state");
    // On exit, take the kids with us: stop any running agent process groups and the music player.
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            get_bootstrap,
            list_projects,
            add_project,
            remove_project,
            set_active_project,
            list_providers,
            save_provider,
            delete_provider,
            set_api_key,
            delete_api_key,
            fetch_models,
            set_default_model,
            detect_harnesses_cmd,
            set_harness_path,
            send_chat,
            ai_complete,
            stop_generation,
            list_conversations,
            create_conversation,
            get_conversation,
            rename_conversation,
            delete_conversation,
            mcp_curated,
            list_mcp_servers,
            install_mcp_server,
            add_custom_mcp,
            connect_mcp_server,
            set_mcp_enabled,
            set_mcp_token,
            remove_mcp_server,
            call_mcp_tool,
            apply_mcp_to_opencode,
            git_info,
            git_log,
            git_show,
            git_working_diff,
            git_review_context,
            commands::git_branches,
            commands::git_action,
            commands::git_checkout_commit,
            list_workspace_files_cmd,
            read_workspace_file_cmd,
            write_workspace_file_cmd,
            create_workspace_file_cmd,
            delete_workspace_file_cmd,
            start_preview,
            stop_preview,
            list_memories,
            add_memory,
            update_memory,
            delete_memory,
            memory_graph,
            search_memories,
            export_obsidian,
            import_obsidian,
            music_state,
            music_poll,
            music_add_files,
            music_add_folder,
            music_remove_track,
            music_clear,
            music_play,
            music_toggle,
            music_stop,
            music_next,
            music_prev,
            music_set_volume,
            start_agent_run,
            stop_agent_run,
            list_agent_runs,
            get_agent_run,
            delete_agent_run,
            terminal_list,
            terminal_start,
            terminal_write,
            terminal_resize,
            terminal_history,
            terminal_close,
            terminal_interrupt,
            task_list,
            task_create,
            task_delete,
            task_action,
            scheduler_tick,
            list_approvals,
            decide_approval,
            opencode_models,
            commands::session_list,
            commands::session_get,
            commands::session_start,
            commands::session_stop,
            commands::session_interrupt,
            commands::session_output,
            commands::session_events,
            commands::session_resume,
            commands::session_set_state,
            commands::sessions_active,
            commands::sessions_stop_all,
            commands::task_update,
            commands::task_depend,
            commands::task_assign,
            commands::task_history,
            commands::scheduler_decisions,
            commands::scheduler_ready,
            commands::worktree_list,
            commands::worktree_create,
            commands::worktree_assign,
            commands::worktree_inspect,
            commands::worktree_remove,
            commands::conflict_detect,
            commands::conflict_list,
            commands::conflict_resolve,
            commands::checkpoint_list,
            commands::checkpoint_files,
            commands::checkpoint_create,
            commands::checkpoint_update,
            commands::checkpoint_plan,
            commands::checkpoint_restore,
            commands::checkpoint_delete,
            commands::checkpoint_compare,
            commands::checkpoint_compare_workspace,
            commands::verify_profiles,
            commands::verify_save_profile,
            commands::verify_delete_profile,
            commands::verify_run,
            commands::verify_rerun,
            commands::verify_runs,
            commands::verify_get_run,
            commands::verify_cancel,
            commands::permission_list,
            commands::permission_set,
            commands::approval_history,
            commands::approval_request,
            commands::audit_list,
            commands::events_since,
            commands::events_replay,
            commands::skills_list,
            commands::skills_catalog,
            commands::skills_save,
            commands::skills_install,
            commands::skills_set_enabled,
            commands::skills_delete,
            commands::skills_executions,
            commands::skills_execute,
            commands::telemetry_summary,
            commands::telemetry_metrics,
            commands::telemetry_prune,
            commands::diagnostics_run,
            commands::mcp_tool_permissions,
            commands::mcp_set_tool_permission,
            commands::mcp_server_permissions,
            commands::mcp_set_server_permission,
            commands::mcp_audit,
            commands::add_stdio_mcp,
            commands::session_input,
            commands::events_prune,
            commands::audit_prune,
            commands::approval_cancel,
            commands::permission_check,
            commands::verify_summary,
            commands::verify_run_check,
            commands::git_stage,
            commands::git_unstage,
            commands::git_discard,
            commands::git_stage_all,
            commands::git_unstage_all,
            commands::search_workspace_text_cmd,
            commands::git_merge,
            commands::git_merge_continue,
            commands::git_merge_abort,
            commands::git_stash,
            commands::git_stash_pop,
            commands::github_token_status,
            commands::github_set_token,
            commands::github_clear_token,
            commands::github_overview,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Kelmis");
    app.run(|app_handle, event| {
        if let tauri::RunEvent::Exit = event {
            let state = app_handle.state::<AppState>();
            state.agents.stop_all();
            state.sessions.stop_all();
            state.terminals.terminate_all();
            state.verifications.cancel_all();
            let _ = state.music.stop(&state.db);
        }
    });
}
