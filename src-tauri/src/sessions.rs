use crate::agents::{self, AgentEvent, AgentEventKind, AgentHarness};
use crate::audit;
use crate::db::Database;
use crate::events;
use crate::security::{now_ms, redact_secrets, validate_workspace};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::AppHandle;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub const SESSION_STATES: &[&str] = &[
    "starting", "running", "idle", "waiting_approval", "blocked", "completed", "failed", "stopping", "stopped", "disconnected",
];
const MAX_OUTPUT_ROWS: i64 = 500;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentSession {
    pub id: String,
    pub project_id: String,
    pub workspace: String,
    pub runtime: String,
    pub model: String,
    pub working_dir: String,
    pub branch: String,
    pub worktree_id: String,
    pub state: String,
    pub pid: i64,
    pub exit_code: Option<i64>,
    pub permission_profile: String,
    pub mcp_access: String,
    pub context: Value,
    pub metadata: Value,
    pub prompt: String,
    pub created: i64,
    pub started: Option<i64>,
    pub ended: Option<i64>,
    pub last_active: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionOutput {
    pub id: i64,
    pub session_id: String,
    pub ts: i64,
    pub stream: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionRequest {
    #[serde(default)]
    pub project_id: String,
    pub workspace: String,
    pub runtime: String,
    #[serde(default)]
    pub model: String,
    pub prompt: String,
    #[serde(default)]
    pub permission_profile: String,
    #[serde(default)]
    pub mcp_access: String,
    #[serde(default)]
    pub worktree_id: String,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub metadata: Value,
}

struct SessionProc {
    pid: u32,
    cancel: Arc<AtomicBool>,
    stdin: Arc<tokio::sync::Mutex<Option<tokio::process::ChildStdin>>>,
}

#[derive(Default)]
pub struct SessionManager {
    procs: Mutex<HashMap<String, SessionProc>>,
}

impl SessionManager {
    pub fn interrupt(&self, id: &str) -> bool {
        let pid = self.procs.lock().unwrap().get(id).map(|p| p.pid);
        if let Some(pid) = pid {
            if pid > 0 {
                #[cfg(unix)]
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGINT);
                }
            }
            return true;
        }
        false
    }

    /// SIGTERM to the session's process group, with a delayed SIGKILL if it ignores us.
    pub fn stop(&self, id: &str) -> Option<u32> {
        let proc = self.procs.lock().unwrap().get(id).map(|p| (p.pid, p.cancel.clone()));
        if let Some((pid, cancel)) = proc {
            cancel.store(true, Ordering::Relaxed);
            if pid > 0 {
                #[cfg(unix)]
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGTERM);
                }
                agents::schedule_force_kill(pid);
            }
            return Some(pid);
        }
        None
    }

    pub fn stop_all(&self) {
        let ids: Vec<String> = self.procs.lock().unwrap().keys().cloned().collect();
        for id in ids {
            self.stop(&id);
        }
    }

    pub fn active_pids(&self) -> Vec<(String, u32)> {
        self.procs.lock().unwrap().iter().map(|(k, v)| (k.clone(), v.pid)).collect()
    }

    pub fn is_active(&self, id: &str) -> bool {
        self.procs.lock().unwrap().contains_key(id)
    }

    pub async fn send_input(&self, id: &str, text: &str) -> Result<(), String> {
        let stdin = self.procs.lock().unwrap().get(id).map(|p| p.stdin.clone());
        let Some(stdin) = stdin else { return Err("Session is not running.".into()) };
        let mut guard = stdin.lock().await;
        let Some(handle) = guard.as_mut() else {
            return Err("This session's runtime does not accept follow-up input on stdin.".into());
        };
        handle.write_all(text.as_bytes()).await.map_err(|e| format!("Could not write to session input: {e}"))?;
        if !text.ends_with('\n') {
            handle.write_all(b"\n").await.map_err(|e| format!("Could not write to session input: {e}"))?;
        }
        let _ = handle.flush().await;
        Ok(())
    }
}

fn validate_profile(runtime: AgentHarness, profile: &str) -> Result<Vec<String>, String> {
    let profile = if profile.trim().is_empty() { "standard" } else { profile.trim() };
    match profile {
        "standard" => Ok(vec![]),
        "read_only" => match runtime {
            AgentHarness::Claude => Ok(vec!["--permission-mode".into(), "plan".into()]),
            AgentHarness::Codex => Ok(vec!["--sandbox".into(), "read-only".into()]),
            AgentHarness::OpenCode => Err("OpenCode does not expose a read-only permission profile in this version.".into()),
        },
        other => Err(format!("Unknown permission profile: {other}")),
    }
}

fn validate_mcp_access(runtime: AgentHarness, access: &str) -> Result<Vec<String>, String> {
    let access = if access.trim().is_empty() { "inherit" } else { access.trim() };
    match access {
        "inherit" => Ok(vec![]),
        "none" => match runtime {
            AgentHarness::Claude => Ok(vec!["--strict-mcp-config".into()]),
            _ => Err(format!("{} does not support disabling runtime MCP servers via a flag.", runtime.label())),
        },
        other => Err(format!("Unknown MCP access mode: {other}")),
    }
}

/// Builds the runtime argv, rejecting unsupported options instead of silently dropping them.
pub fn build_session_args(runtime: AgentHarness, model: &str, profile: &str, mcp_access: &str) -> Result<Vec<String>, String> {
    let mut args = validate_profile(runtime, profile)?;
    args.extend(validate_mcp_access(runtime, mcp_access)?);
    args.extend(agents::build_agent_args(runtime, model));
    Ok(args)
}

fn row_to_session(r: &rusqlite::Row<'_>) -> rusqlite::Result<AgentSession> {
    let ctx: String = r.get(13)?;
    let meta: String = r.get(14)?;
    Ok(AgentSession {
        id: r.get(0)?,
        project_id: r.get(1)?,
        workspace: r.get(2)?,
        runtime: r.get(3)?,
        model: r.get(4)?,
        working_dir: r.get(5)?,
        branch: r.get(6)?,
        worktree_id: r.get(7)?,
        state: r.get(8)?,
        pid: r.get(9)?,
        exit_code: r.get(10)?,
        permission_profile: r.get(11)?,
        mcp_access: r.get(12)?,
        context: serde_json::from_str(&ctx).unwrap_or(Value::Null),
        metadata: serde_json::from_str(&meta).unwrap_or(Value::Null),
        prompt: r.get(15)?,
        created: r.get(16)?,
        started: r.get(17)?,
        ended: r.get(18)?,
        last_active: r.get(19)?,
    })
}

const SESSION_COLS: &str = "id, project_id, workspace, runtime, model, working_dir, branch, worktree_id, state, pid, exit_code, permission_profile, mcp_access, context_json, metadata_json, prompt, created, started, ended, last_active";

pub fn get_session(db: &Database, id: &str) -> Option<AgentSession> {
    use rusqlite::OptionalExtension;
    db.query(|conn| {
        conn.query_row(&format!("SELECT {SESSION_COLS} FROM agent_sessions WHERE id = ?"), params![id], row_to_session).optional()
    })
    .ok()
    .flatten()
}

pub fn list_sessions(db: &Database, project_id: Option<&str>, limit: i64) -> Vec<AgentSession> {
    let limit = limit.clamp(1, 500);
    db.query(|conn| {
        let (sql, args): (String, Vec<String>) = match project_id.filter(|s| !s.trim().is_empty()) {
            Some(p) => (
                format!("SELECT {SESSION_COLS} FROM agent_sessions WHERE project_id = ? ORDER BY created DESC LIMIT ?"),
                vec![p.to_string(), limit.to_string()],
            ),
            None => (format!("SELECT {SESSION_COLS} FROM agent_sessions ORDER BY created DESC LIMIT ?"), vec![limit.to_string()]),
        };
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), row_to_session)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

fn set_state(app: Option<&AppHandle>, db: &Database, id: &str, state: &str, exit_code: Option<i64>) -> Option<AgentSession> {
    let now = now_ms();
    let ended = matches!(state, "completed" | "failed" | "stopped" | "disconnected").then_some(now);
    let _ = db.query(|conn| {
        conn.execute(
            "UPDATE agent_sessions SET state = ?, exit_code = COALESCE(?, exit_code), last_active = ?, ended = COALESCE(?, ended) WHERE id = ?",
            params![state, exit_code, now, ended, id],
        )?;
        Ok(())
    });
    let session = get_session(db, id);
    if let Some(s) = &session {
        if ended.is_some() {
            crate::skills::sync_execution_status(db, id, state);
            crate::telemetry::record_metric(db, "agent_session_ended", 1.0, "count", "sessions", "counter", "", &s.runtime, &s.id, &s.project_id);
            if let Some(started) = s.started {
                if let Some(end) = s.ended {
                    crate::telemetry::record_metric(db, "agent_session_duration_ms", end.saturating_sub(started) as f64, "ms", "sessions", "histogram", "", &s.runtime, &s.id, &s.project_id);
                }
            }
        }
        events::emit(app, db, "agent.status", &s.project_id, &s.id, json!({"state": state, "exit_code": exit_code}));
    }
    session
}

fn append_output(app: Option<&AppHandle>, db: &Database, session: &AgentSession, stream: &str, text: &str) {
    let clean = redact_secrets(text);
    let capped: String = clean.chars().take(12_000).collect();
    let _ = db.query(|conn| {
        conn.execute(
            "INSERT INTO session_output(session_id, ts, stream, text) VALUES(?, ?, ?, ?)",
            params![session.id, now_ms(), stream, capped],
        )?;
        conn.execute(
            "DELETE FROM session_output WHERE session_id = ? AND id NOT IN (SELECT id FROM session_output WHERE session_id = ? ORDER BY id DESC LIMIT ?)",
            params![session.id, session.id, MAX_OUTPUT_ROWS],
        )?;
        Ok(())
    });
    events::emit(
        app,
        db,
        if stream == "stderr" { "terminal.output" } else { "agent.output" },
        &session.project_id,
        &session.id,
        json!({"stream": stream, "text": capped}),
    );
}

fn map_agent_event(kind: &AgentEventKind, ev: &AgentEvent) -> &'static str {
    let title = ev.title.to_lowercase();
    match kind {
        AgentEventKind::Thought => "agent.thought",
        AgentEventKind::Read => "agent.tool_call.started",
        AgentEventKind::Tool => {
            if title.contains("result") {
                "agent.tool_call.completed"
            } else {
                "agent.tool_call.started"
            }
        }
        AgentEventKind::Write => {
            if title.contains("delete") || title.contains("remove") {
                "agent.file_deleted"
            } else if title.contains("create") {
                "agent.file_created"
            } else {
                "agent.file_modified"
            }
        }
        AgentEventKind::Command => "agent.command",
        AgentEventKind::Output => "agent.output",
        AgentEventKind::Error => "agent.error",
        AgentEventKind::Info => "agent.progress",
    }
}

fn emit_agent_event(app: Option<&AppHandle>, db: &Database, session: &AgentSession, ev: AgentEvent) {
    let kind = map_agent_event(&ev.kind, &ev);
    events::emit(
        app,
        db,
        kind,
        &session.project_id,
        &session.id,
        json!({"title": ev.title, "text": ev.text, "detail": ev.detail, "kind": format!("{:?}", ev.kind).to_lowercase()}),
    );
}

/// Marks sessions that were mid-flight when the app last closed as `disconnected` (processes do not survive).
pub fn recover_on_startup(db: &Database) -> usize {
    db.query(|conn| {
        conn.execute(
            "UPDATE agent_sessions SET state = 'disconnected', ended = ?, last_active = ? WHERE state IN ('starting', 'running', 'idle', 'waiting_approval', 'blocked', 'stopping')",
            params![now_ms(), now_ms()],
        )
    })
    .unwrap_or(0)
}

#[allow(clippy::too_many_arguments)]
pub fn start_session_with_executable(
    app: Option<AppHandle>,
    db: Arc<Database>,
    manager: Arc<SessionManager>,
    request: SessionRequest,
    executable: PathBuf,
) -> Result<AgentSession, String> {
    let runtime = AgentHarness::from_id(request.runtime.trim()).ok_or_else(|| "Unknown agent runtime.".to_string())?;
    let prompt = request.prompt.trim().to_string();
    if prompt.is_empty() {
        return Err("Write a prompt for the agent first.".into());
    }
    if prompt.chars().count() > 20_000 {
        return Err("Prompt is too long (limit 20,000 characters).".into());
    }
    let workspace = validate_workspace(&request.workspace)?;
    let args = build_session_args(runtime, &request.model, &request.permission_profile, &request.mcp_access)?;
    let profile = if request.permission_profile.trim().is_empty() { "standard" } else { request.permission_profile.trim() };
    let mcp_access = if request.mcp_access.trim().is_empty() { "inherit" } else { request.mcp_access.trim() };
    // worktree sessions point workspace at the worktree checkout, so this is always the session cwd.
    let working_dir = workspace.clone();
    if !working_dir.is_dir() {
        return Err("Session working directory does not exist.".into());
    }
    let id = uuid::Uuid::new_v4().to_string();
    let now = now_ms();
    let metadata = if request.metadata.is_null() { json!({}) } else { request.metadata.clone() };
    db.query(|conn| {
        conn.execute(
            "INSERT INTO agent_sessions(id, project_id, workspace, runtime, model, working_dir, branch, worktree_id, state, permission_profile, mcp_access, context_json, metadata_json, prompt, created, last_active)
             VALUES(?, ?, ?, ?, ?, ?, ?, ?, 'starting', ?, ?, '{}', ?, ?, ?, ?)",
            params![
                id,
                request.project_id.trim(),
                workspace.to_string_lossy(),
                runtime.id(),
                request.model.trim(),
                working_dir.to_string_lossy(),
                request.branch.trim(),
                request.worktree_id.trim(),
                profile,
                mcp_access,
                metadata.to_string(),
                prompt,
                now,
                now
            ],
        )?;
        Ok(())
    })?;
    let session = get_session(&db, &id).ok_or_else(|| "Session was not saved.".to_string())?;
    events::emit(app.as_ref(), &db, "agent.starting", &session.project_id, &session.id, json!({"runtime": runtime.id(), "workspace": session.workspace}));

    let mut cmd = tokio::process::Command::new(&executable);
    cmd.args(&args)
        .current_dir(&working_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::piped())
        .kill_on_drop(true);
    if agents::agent_prompt_via_stdin(runtime) {
        // Prompt goes in via stdin for Claude, then stdin closes so `-p` knows the prompt is done.
    } else {
        cmd.arg("--").arg(&prompt);
    }
    #[cfg(unix)]
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            let msg = format!("Could not start {}: {e}", runtime.label());
            set_state(app.as_ref(), &db, &id, "failed", None);
            events::emit(app.as_ref(), &db, "agent.error", &session.project_id, &id, json!({"error": msg}));
            return Err(msg);
        }
    };
    let pid = child.id().unwrap_or(0);
    let cancel = Arc::new(AtomicBool::new(false));
    let stdin_handle: Arc<tokio::sync::Mutex<Option<tokio::process::ChildStdin>>> = if agents::agent_prompt_via_stdin(runtime) {
        if let Some(mut stdin) = child.stdin.take() {
            // this fn isn't async, so feed the prompt from a side task
            let input = format!("{prompt}\n");
            tokio::spawn(async move {
                let _ = stdin.write_all(input.as_bytes()).await;
                let _ = stdin.shutdown().await;
            });
        }
        Arc::new(tokio::sync::Mutex::new(None))
    } else {
        Arc::new(tokio::sync::Mutex::new(child.stdin.take()))
    };
    manager.procs.lock().unwrap().insert(id.clone(), SessionProc { pid, cancel: cancel.clone(), stdin: stdin_handle });
    let _ = db.query(|conn| {
        conn.execute("UPDATE agent_sessions SET state = 'running', pid = ?, started = ?, last_active = ? WHERE id = ?", params![pid, now_ms(), now_ms(), id])?;
        Ok(())
    });
    audit::record(&db, "agent", "agent.started", &id, &session.workspace, "ok", runtime.id());
    events::emit(app.as_ref(), &db, "agent.started", &session.project_id, &id, json!({"runtime": runtime.id(), "pid": pid, "model": session.model}));

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let db_task = db.clone();
    let manager_task = manager.clone();
    let session_task = get_session(&db, &id).unwrap_or(session.clone());
    let app_task = app.clone();
    let label = runtime.label();

    tokio::spawn(async move {
        let mut out_task = None;
        if let Some(out) = stdout {
            let app = app_task.clone();
            let db = db_task.clone();
            let session = session_task.clone();
            out_task = Some(tokio::spawn(async move {
                let mut lines = BufReader::new(out).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    append_output(app.as_ref(), &db, &session, "stdout", &line);
                    for ev in agents::parse_agent_line(runtime, &line) {
                        emit_agent_event(app.as_ref(), &db, &session, ev);
                    }
                }
            }));
        }
        let mut err_task = None;
        if let Some(err) = stderr {
            let app = app_task.clone();
            let db = db_task.clone();
            let session = session_task.clone();
            err_task = Some(tokio::spawn(async move {
                let mut lines = BufReader::new(err).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if !line.trim().is_empty() {
                        append_output(app.as_ref(), &db, &session, "stderr", &line);
                    }
                }
            }));
        }
        let wait_result = child.wait().await;
        if let Some(t) = out_task {
            let _ = t.await;
        }
        if let Some(t) = err_task {
            let _ = t.await;
        }
        let exit_code = wait_result.as_ref().ok().and_then(|s| s.code()).map(|c| c as i64);
        let state = if cancel.load(Ordering::Relaxed) {
            "stopped"
        } else if wait_result.as_ref().map(|s| s.success()).unwrap_or(false) {
            "completed"
        } else {
            "failed"
        };
        manager_task.procs.lock().unwrap().remove(&id);
        set_state(app_task.as_ref(), &db_task, &id, state, exit_code);
        audit::record(&db_task, "agent", "agent.finished", &id, &session_task.workspace, state, &format!("exit={exit_code:?}"));
        if state == "failed" {
            let msg = match &wait_result {
                Ok(s) => format!("{label} exited with status {}", s.code().map(|c| c.to_string()).unwrap_or_else(|| "signal".into())),
                Err(e) => format!("Could not wait for {label}: {e}"),
            };
            events::emit(app_task.as_ref(), &db_task, "agent.error", &session_task.project_id, &id, json!({"error": msg}));
        }
        events::emit(
            app_task.as_ref(),
            &db_task,
            if state == "completed" { "agent.completed" } else { "agent.stopped" },
            &session_task.project_id,
            &id,
            json!({"state": state, "exit_code": exit_code}),
        );
    });

    Ok(get_session(&db, &session.id).unwrap_or(session))
}

/// Spawns a session using the resolved harness executable for its runtime.
pub fn start_session(
    app: Option<AppHandle>,
    db: Arc<Database>,
    manager: Arc<SessionManager>,
    overrides: &HashMap<String, String>,
    request: SessionRequest,
) -> Result<AgentSession, String> {
    let runtime = AgentHarness::from_id(request.runtime.trim()).ok_or_else(|| "Unknown agent runtime.".to_string())?;
    let executable = agents::resolve_executable(runtime, overrides.get(runtime.id()).map(|s| s.as_str()))
        .ok_or_else(|| format!("{} is not installed or not on PATH. Set its executable path in the Agents page.", runtime.label()))?;
    start_session_with_executable(app, db, manager, request, executable)
}

/// Stops a session's process group and marks it stopping; the reader task flips it to stopped on exit.
pub fn stop_session(app: Option<&AppHandle>, db: &Database, manager: &SessionManager, id: &str) -> Result<AgentSession, String> {
    let session = get_session(db, id).ok_or_else(|| "Session not found.".to_string())?;
    if !manager.is_active(id) {
        if matches!(session.state.as_str(), "completed" | "failed" | "stopped" | "disconnected") {
            return Ok(session);
        }
        set_state(app, db, id, "stopped", session.exit_code);
        return get_session(db, id).ok_or_else(|| "Session not found.".into());
    }
    set_state(app, db, id, "stopping", None);
    manager.stop(id);
    audit::record(db, "user", "agent.stop_requested", id, &session.workspace, "ok", "");
    get_session(db, id).ok_or_else(|| "Session not found.".into())
}

pub fn interrupt_session(app: Option<&AppHandle>, db: &Database, manager: &SessionManager, id: &str) -> Result<bool, String> {
    if !manager.is_active(id) {
        return Err("Session is not running.".into());
    }
    let ok = manager.interrupt(id);
    if ok {
        events::emit(app, db, "agent.status", "", id, json!({"state": "running", "interrupted": true}));
    }
    Ok(ok)
}

/// Resume = spawn a fresh process for the same session record (new pid). A dead OS process cannot be revived.
pub fn resume_session(
    app: Option<AppHandle>,
    db: Arc<Database>,
    manager: Arc<SessionManager>,
    overrides: &HashMap<String, String>,
    id: &str,
    prompt: Option<String>,
) -> Result<AgentSession, String> {
    let old = get_session(&db, id).ok_or_else(|| "Session not found.".to_string())?;
    if manager.is_active(id) || matches!(old.state.as_str(), "starting" | "running" | "idle" | "waiting_approval" | "blocked" | "stopping") {
        return Err("Session is still active; interrupt or stop it first.".into());
    }
    let runtime = AgentHarness::from_id(&old.runtime).ok_or_else(|| "Session has an unknown runtime.".to_string())?;
    let executable = agents::resolve_executable(runtime, overrides.get(runtime.id()).map(|s| s.as_str()))
        .ok_or_else(|| format!("{} is not installed or not on PATH.", runtime.label()))?;
    let next_prompt = prompt.map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).unwrap_or_else(|| old.prompt.clone());
    if next_prompt.is_empty() {
        return Err("No prompt stored for this session; provide one to resume.".into());
    }
    let id_new = uuid::Uuid::new_v4().to_string();
    // Keep the old record untouched and create a linked successor session; nothing pretends the old pid is alive.
    db.query(|conn| {
        conn.execute(
            "INSERT INTO agent_sessions(id, project_id, workspace, runtime, model, working_dir, branch, worktree_id, state, permission_profile, mcp_access, context_json, metadata_json, prompt, created, last_active)
             VALUES(?, ?, ?, ?, ?, ?, ?, ?, 'starting', ?, ?, '{}', ?, ?, ?, ?)",
            params![
                id_new,
                old.project_id,
                old.workspace,
                old.runtime,
                old.model,
                old.working_dir,
                old.branch,
                old.worktree_id,
                old.permission_profile,
                old.mcp_access,
                json!({"resumed_from": old.id}).to_string(),
                next_prompt,
                now_ms(),
                now_ms()
            ],
        )?;
        Ok(())
    })?;
    let _ = db.query(|conn| {
        conn.execute("UPDATE agent_sessions SET state = 'disconnected', ended = COALESCE(ended, ?) WHERE id = ?", params![now_ms(), id])?;
        Ok(())
    });
    let mut req = SessionRequest {
        project_id: old.project_id.clone(),
        workspace: old.working_dir.clone(),
        runtime: old.runtime.clone(),
        model: old.model.clone(),
        prompt: next_prompt,
        permission_profile: old.permission_profile.clone(),
        mcp_access: old.mcp_access.clone(),
        worktree_id: old.worktree_id.clone(),
        branch: old.branch.clone(),
        metadata: json!({"resumed_from": old.id}),
    };
    // Reuse the pre-created id by starting normally and copying linkage; simplest is to start and remove the placeholder.
    let _ = db.query(|conn| {
        conn.execute("DELETE FROM agent_sessions WHERE id = ?", params![id_new])?;
        Ok(())
    });
    req.metadata = json!({"resumed_from": old.id});
    let session = start_session_with_executable(app.clone(), db.clone(), manager, req, executable)?;
    let _ = db.query(|conn| {
        conn.execute("UPDATE agent_sessions SET metadata_json = ? WHERE id = ?", params![json!({"resumed_from": old.id}).to_string(), session.id])?;
        Ok(())
    });
    events::emit(app.as_ref(), &db, "agent.resumed", &session.project_id, &session.id, json!({"previous_session": old.id}));
    get_session(&db, &session.id).ok_or_else(|| "Session was not saved.".into())
}

pub fn session_output(db: &Database, session_id: &str, limit: i64) -> Vec<SessionOutput> {
    db.query(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, session_id, ts, stream, text FROM (
                SELECT id, session_id, ts, stream, text FROM session_output WHERE session_id = ? ORDER BY id DESC LIMIT ?
             ) ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![session_id, limit.clamp(1, 2000)], |r| {
            Ok(SessionOutput { id: r.get(0)?, session_id: r.get(1)?, ts: r.get(2)?, stream: r.get(3)?, text: r.get(4)? })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

/// Marks a session as waiting for approval / blocked / idle, called by the task scheduler and approval flow.
pub fn set_session_state(app: Option<&AppHandle>, db: &Database, id: &str, state: &str) -> Result<AgentSession, String> {
    if !SESSION_STATES.contains(&state) {
        return Err(format!("Unknown session state: {state}"));
    }
    set_state(app, db, id, state, None).ok_or_else(|| "Session not found.".to_string())
}

pub fn session_events(db: &Database, session_id: &str, since: i64, limit: i64) -> Vec<events::AppEvent> {
    events::list_since(db, since, None, Some(session_id), limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp_script(body: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("nivora-sess-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("fake-agent.sh");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        (dir, path)
    }

    #[tokio::test]
    async fn session_lifecycle_persists_output_and_events() {
        let (ws, script) = temp_script("echo 'hello from agent'\necho 'oops' >&2\nexit 0");
        let db = Arc::new(Database::open_in_memory().unwrap());
        let manager = Arc::new(SessionManager::default());
        let req = SessionRequest {
            project_id: "p1".into(),
            workspace: ws.to_string_lossy().to_string(),
            runtime: "claude".into(),
            model: "".into(),
            prompt: "say hi".into(),
            permission_profile: "standard".into(),
            mcp_access: "inherit".into(),
            worktree_id: "".into(),
            branch: "".into(),
            metadata: json!({}),
        };
        let session = start_session_with_executable(None, db.clone(), manager.clone(), req, script).unwrap();
        assert_eq!(session.state, "running");
        for _ in 0..50 {
            // async sleep, a blocking one froze the runtime lol
            tokio::time::sleep(Duration::from_millis(50)).await;
            if !manager.is_active(&session.id) {
                break;
            }
        }
        let final_session = get_session(&db, &session.id).unwrap();
        assert_eq!(final_session.state, "completed");
        assert_eq!(final_session.exit_code, Some(0));
        let output = session_output(&db, &session.id, 50);
        assert!(output.iter().any(|o| o.text.contains("hello from agent")));
        assert!(output.iter().any(|o| o.stream == "stderr"));
        let evs = session_events(&db, &session.id, 0, 100);
        assert!(evs.iter().any(|e| e.kind == "agent.started"));
        assert!(evs.iter().any(|e| e.kind == "agent.completed"));
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn rejects_unsupported_runtime_config_instead_of_ignoring_it() {
        assert!(build_session_args(AgentHarness::Claude, "m", "read_only", "inherit").unwrap().contains(&"--permission-mode".to_string()));
        assert!(build_session_args(AgentHarness::OpenCode, "m", "read_only", "inherit").is_err());
        assert!(build_session_args(AgentHarness::Claude, "m", "standard", "none").unwrap().contains(&"--strict-mcp-config".to_string()));
        assert!(build_session_args(AgentHarness::Codex, "m", "standard", "none").is_err());
        assert!(build_session_args(AgentHarness::Claude, "m", "yolo", "inherit").is_err());
        // Never auto-approve anything.
        for rt in [AgentHarness::Claude, AgentHarness::Codex, AgentHarness::OpenCode] {
            let args = build_session_args(rt, "m", "standard", "inherit").unwrap();
            assert!(!args.iter().any(|a| a.contains("auto") || a.contains("yolo") || a == "--dangerously-skip-permissions"));
        }
    }

    #[test]
    fn startup_recovery_marks_running_sessions_disconnected() {
        let db = Database::open_in_memory().unwrap();
        db.query(|c| {
            c.execute(
                "INSERT INTO agent_sessions(id, workspace, runtime, working_dir, state, created, last_active) VALUES('s1', '/tmp', 'claude', '/tmp', 'running', 1, 1)",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        assert_eq!(recover_on_startup(&db), 1);
        assert_eq!(get_session(&db, "s1").unwrap().state, "disconnected");
    }
}
