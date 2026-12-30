//! Commands for the orchestration modules: sessions, worktrees, checkpoints, verification,
//! skills, telemetry, diagnostics, permissions, events and audit.
//! Paths always come from the saved project, never from the webview.
use super::*;
use crate::diagnostics;
use crate::github;
use crate::mcp::{self, McpAuditEntry, ServerPermission, ToolPermission};
use crate::skills::{self, Skill, SkillExecution, SkillInput};
use crate::telemetry::{self, Metric, TelemetrySummary};
use crate::{approvals as ap, audit, checkpoints as ck, events, sessions as ss, tasks as tk, verify as vf, worktrees as wt};
use serde::Deserialize;

type S<'a> = State<'a, AppState>;
type R<T> = Result<T, String>;

// running stuff on your machine needs a clear yes first, no sneaky runs
fn need_yes(confirmed: bool) -> R<()> {
    if confirmed { Ok(()) } else { Err("Confirm this action first.".into()) }
}

// ---- agents / sessions ----

#[tauri::command]
pub fn session_list(state: S, project_id: Option<String>, limit: Option<i64>) -> Vec<ss::AgentSession> {
    ss::list_sessions(&state.db, project_id.as_deref(), limit.unwrap_or(100))
}

#[tauri::command]
pub fn session_get(state: S, id: String) -> Option<ss::AgentSession> {
    ss::get_session(&state.db, &id)
}

#[tauri::command]
pub async fn session_start(app: AppHandle, state: S<'_>, mut request: ss::SessionRequest) -> R<ss::AgentSession> {
    if request.prompt.trim().is_empty() {
        return Err("Write a prompt for the agent first.".into());
    }
    if request.prompt.chars().count() > 20_000 {
        return Err("Prompt is too long (limit 20,000 characters).".into());
    }
    if request.project_id.trim().is_empty() {
        request.project_id = state.db.get_setting("active_project").unwrap_or_default();
    }
    let project = state.db.get_project(&request.project_id).ok_or_else(|| "Select a workspace project first.".to_string())?;
    let root = validate_workspace(&project.path)?;
    // The session workspace must be the registered project itself or a managed worktree of it.
    let requested = validate_workspace(&request.workspace)?;
    let managed = worktrees::worktree_base_dir().ok().is_some_and(|base| {
        let base = base.canonicalize().unwrap_or(base);
        requested.starts_with(&base)
    });
    if requested != root && !managed {
        return Err("Agents can only run inside the active workspace or one of its worktrees.".into());
    }
    if request.runtime.trim().is_empty() {
        request.runtime = "opencode".into();
    }
    if request.permission_profile.trim().is_empty() {
        request.permission_profile = "standard".into();
    }
    request.workspace = requested.to_string_lossy().to_string();
    let overrides = harness_overrides(&state.db);
    let session = ss::start_session(Some(app), state.db.clone(), state.sessions.clone(), &overrides, request)?;
    telemetry::record_metric(&state.db, "agent_session_started", 1.0, "count", "sessions", "counter", "", &session.runtime, &session.id, &session.project_id);
    Ok(session)
}

#[tauri::command]
pub fn session_stop(app: AppHandle, state: S, id: String) -> R<ss::AgentSession> {
    let s = ss::stop_session(Some(&app), &state.db, &state.sessions, &id)?;
    Ok(s)
}

#[tauri::command]
pub fn session_interrupt(app: AppHandle, state: S, id: String) -> R<bool> {
    ss::interrupt_session(Some(&app), &state.db, &state.sessions, &id)
}

#[tauri::command]
pub fn session_output(state: S, id: String, limit: Option<i64>) -> Vec<ss::SessionOutput> {
    ss::session_output(&state.db, &id, limit.unwrap_or(500))
}

#[tauri::command]
pub fn session_events(state: S, id: String, since: Option<i64>, limit: Option<i64>) -> Vec<events::AppEvent> {
    ss::session_events(&state.db, &id, since.unwrap_or(0), limit.unwrap_or(500))
}

#[tauri::command]
pub fn session_resume(app: AppHandle, state: S, id: String, prompt: Option<String>) -> R<ss::AgentSession> {
    let overrides = harness_overrides(&state.db);
    ss::resume_session(Some(app), state.db.clone(), state.sessions.clone(), &overrides, &id, prompt)
}

#[tauri::command]
pub fn session_set_state(app: AppHandle, state: S, id: String, new_state: String) -> R<ss::AgentSession> {
    ss::set_session_state(Some(&app), &state.db, &id, &new_state)
}

#[tauri::command]
pub fn sessions_active(state: S) -> Vec<(String, u32)> {
    state.sessions.active_pids()
}

// emergency stop: kill every active agent session, approval-gated only by an explicit click
#[tauri::command]
pub fn sessions_stop_all(app: AppHandle, state: S) -> R<usize> {
    let active: Vec<ss::AgentSession> = ss::list_sessions(&state.db, None, 200)
        .into_iter()
        .filter(|s| matches!(s.state.as_str(), "starting" | "running" | "idle" | "waiting_approval" | "blocked" | "stopping"))
        .collect();
    let mut stopped = 0;
    for s in active {
        if ss::stop_session(Some(&app), &state.db, &state.sessions, &s.id).is_ok() {
            stopped += 1;
        }
    }
    state.sessions.stop_all();
    Ok(stopped)
}

// ---- tasks ----

#[tauri::command]
pub fn task_update(state: S, id: String, mut patch: tk::TaskUpdate) -> R<tk::Task> {
    patch.requires_approval = Some(true);
    tk::update_task(&state.db, &id, patch)
}

#[tauri::command]
pub fn task_depend(state: S, id: String, on: String, add: bool) -> R<tk::Task> {
    if add { tk::add_dependency(&state.db, &id, &on) } else { tk::remove_dependency(&state.db, &id, &on) }
}

#[tauri::command]
pub fn task_assign(state: S, id: String, agent: String) -> R<tk::Task> {
    tk::assign_task(&state.db, &id, &agent)
}

#[tauri::command]
pub fn task_history(state: S, id: String) -> Vec<tk::SchedulerDecision> {
    tk::task_history(&state.db, &id)
}

#[tauri::command]
pub fn scheduler_decisions(state: S, limit: Option<i64>) -> Vec<tk::SchedulerDecision> {
    tk::recent_decisions(&state.db, limit.unwrap_or(100))
}

#[tauri::command]
pub fn scheduler_ready(state: S) -> Vec<(String, String, String)> {
    tk::recompute_readiness(&state.db)
}

// ---- worktrees ----

#[tauri::command]
pub fn worktree_list(state: S, project_id: Option<String>) -> Vec<wt::Worktree> {
    wt::list_worktrees(&state.db, project_id.as_deref())
}

#[tauri::command]
pub fn worktree_create(app: AppHandle, state: S, project_id: String, branch: String, base_ref: String) -> R<wt::Worktree> {
    wt::create_worktree(Some(&app), &state.db, &project_id, &project_root(&state, &project_id)?, &branch, &base_ref, "")
}

#[tauri::command]
pub fn worktree_assign(state: S, id: String, session_id: String) -> R<wt::Worktree> {
    wt::assign_worktree(&state.db, &id, &session_id)
}

#[tauri::command]
pub fn worktree_inspect(state: S, id: String) -> R<wt::WorktreeStatus> {
    wt::inspect_worktree(&state.db, &id)
}

#[tauri::command]
pub fn worktree_remove(app: AppHandle, state: S, id: String) -> R<()> {
    let tree = wt::get_worktree(&state.db, &id).ok_or("Worktree not found.")?;
    wt::remove_worktree(Some(&app), &state.db, &id, &wt::worktree_base_dir()?, &project_root(&state, &tree.project_id)?)
}

#[tauri::command]
pub fn conflict_detect(app: AppHandle, state: S, project_id: String) -> R<Vec<wt::Conflict>> {
    wt::detect_conflicts(Some(&app), &state.db, &project_id, &project_root(&state, &project_id)?)
}

#[tauri::command]
pub fn conflict_list(state: S, project_id: String) -> Vec<wt::Conflict> {
    wt::list_conflicts(&state.db, &project_id)
}

#[tauri::command]
pub fn conflict_resolve(state: S, id: String) -> R<()> {
    wt::resolve_conflict(&state.db, &id)
}

// ---- checkpoints ----

#[tauri::command]
pub fn checkpoint_list(state: S, project_id: Option<String>) -> Vec<ck::Checkpoint> {
    ck::list_checkpoints(&state.db, project_id.as_deref())
}

#[tauri::command]
pub fn checkpoint_files(state: S, id: String) -> Vec<ck::FileEntry> {
    ck::checkpoint_files(&state.db, &id)
}

#[tauri::command]
pub fn checkpoint_create(app: AppHandle, state: S, project_id: String, description: String, tags: Vec<String>) -> R<ck::Checkpoint> {
    ck::create_checkpoint(Some(&app), &state.db, &project_id, &project_root(&state, &project_id)?, &description, &tags, "manual")
}

#[tauri::command]
pub fn checkpoint_update(state: S, id: String, description: Option<String>, tags: Option<Vec<String>>) -> R<ck::Checkpoint> {
    ck::update_checkpoint_meta(&state.db, &id, description.as_deref(), tags.as_deref())
}

#[tauri::command]
pub fn checkpoint_plan(state: S, project_id: String, id: String) -> R<ck::RestorePlan> {
    ck::plan_restore(&state.db, &id, &project_root(&state, &project_id)?)
}

#[tauri::command]
pub fn checkpoint_restore(app: AppHandle, state: S, project_id: String, id: String, plan_hash: String, confirmed: bool) -> R<ck::RestoreResult> {
    need_yes(confirmed)?;
    ck::apply_restore(Some(&app), &state.db, &ck::base_dir()?, &project_id, &id, &project_root(&state, &project_id)?, &plan_hash, confirmed)
}

#[tauri::command]
pub fn checkpoint_delete(state: S, id: String) -> R<()> {
    ck::delete_checkpoint(&state.db, &ck::base_dir()?, &id)
}

#[tauri::command]
pub fn checkpoint_compare(state: S, a: String, b: String) -> R<ck::CheckpointDiff> {
    ck::compare_checkpoints(&state.db, &a, &b)
}

#[tauri::command]
pub fn checkpoint_compare_workspace(state: S, project_id: String, id: String) -> R<ck::CheckpointDiff> {
    ck::compare_with_workspace(&state.db, &id, &project_root(&state, &project_id)?)
}

// ---- verification ----

#[tauri::command]
pub fn verify_profiles(state: S, project_id: Option<String>) -> Vec<vf::VerificationProfile> {
    vf::list_profiles(&state.db, project_id.as_deref())
}

#[tauri::command]
pub fn verify_save_profile(state: S, id: Option<String>, project_id: String, name: String, description: String, checks: Vec<vf::CheckSpec>) -> R<vf::VerificationProfile> {
    vf::save_profile(&state.db, id.as_deref(), &project_id, &name, &description, &checks)
}

#[tauri::command]
pub fn verify_delete_profile(state: S, id: String) -> R<()> {
    vf::delete_profile(&state.db, &id)
}

#[tauri::command]
pub fn verify_run(app: AppHandle, state: S, project_id: String, profile_id: String, confirmed: bool) -> R<vf::VerificationRun> {
    need_yes(confirmed)?;
    vf::start_profile_run(Some(app), state.db.clone(), state.verifications.clone(), &profile_id, &project_root(&state, &project_id)?, "", "", "", "")
}

#[tauri::command]
pub fn verify_rerun(app: AppHandle, state: S, run_id: String, confirmed: bool) -> R<vf::VerificationRun> {
    need_yes(confirmed)?;
    let run = vf::get_run(&state.db, &run_id).ok_or("Verification run not found.")?;
    vf::rerun_failed(Some(app), state.db.clone(), state.verifications.clone(), &run_id, &project_root(&state, &run.project_id)?)
}

#[tauri::command]
pub fn verify_runs(state: S, project_id: Option<String>) -> Vec<vf::VerificationRun> {
    vf::list_runs(&state.db, project_id.as_deref(), 100)
}

#[tauri::command]
pub fn verify_get_run(state: S, run_id: String) -> Option<vf::VerificationRun> {
    vf::get_run(&state.db, &run_id)
}

#[tauri::command]
pub fn verify_cancel(app: AppHandle, state: S, run_id: String) -> R<()> {
    vf::cancel_run(Some(&app), &state.db, &state.verifications, &run_id)
}

// ---- security + history ----

#[tauri::command]
pub fn permission_list(state: S) -> Vec<ap::PermissionGrant> {
    ap::list_permissions(&state.db)
}

#[tauri::command]
pub fn permission_set(state: S, scope: String, scope_id: String, permission: String, granted: bool) -> R<()> {
    ap::set_permission(&state.db, &scope, &scope_id, &permission, granted)
}

#[tauri::command]
pub fn approval_history(state: S) -> Vec<ap::Approval> {
    ap::list_history(&state.db, 200)
}

#[tauri::command]
pub fn approval_request(state: S, input: ap::ApprovalInput) -> R<ap::Approval> {
    ap::create(&state.db, input)
}

#[tauri::command]
pub fn audit_list(state: S, query: audit::AuditQuery) -> Vec<audit::AuditEntry> {
    audit::list(&state.db, &query)
}

#[tauri::command]
pub fn events_since(state: S, cursor: i64, project_id: Option<String>, session_id: Option<String>) -> Vec<events::AppEvent> {
    events::list_since(&state.db, cursor, project_id.as_deref(), session_id.as_deref(), 500)
}

#[tauri::command]
pub fn events_replay(state: S, project_id: Option<String>, session_id: Option<String>, from_ts: Option<i64>, to_ts: Option<i64>) -> Vec<events::AppEvent> {
    events::replay(&state.db, project_id.as_deref(), session_id.as_deref(), from_ts, to_ts, None, 1000)
}

// ---- skills & recipes ----

#[tauri::command]
pub fn skills_list(state: S, project_id: Option<String>) -> Vec<Skill> {
    skills::list_skills(&state.db, project_id.as_deref())
}

#[tauri::command]
pub fn skills_catalog(state: S) -> Vec<Skill> {
    skills::list_catalog(&state.db)
}

#[tauri::command]
pub fn skills_save(state: S, input: SkillInput) -> R<Skill> {
    skills::save_skill(&state.db, input)
}

#[tauri::command]
pub fn skills_install(state: S, catalog_id: String) -> R<Skill> {
    skills::install_curated(&state.db, &catalog_id)
}

#[tauri::command]
pub fn skills_set_enabled(state: S, id: String, enabled: bool) -> R<Skill> {
    skills::set_enabled(&state.db, &id, enabled)
}

#[tauri::command]
pub fn skills_delete(state: S, id: String) -> R<()> {
    skills::delete_skill(&state.db, &id)
}

#[tauri::command]
pub fn skills_executions(state: S, skill_id: Option<String>) -> Vec<SkillExecution> {
    skills::list_executions(&state.db, skill_id.as_deref(), 100)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn skills_execute(
    app: AppHandle,
    state: S,
    skill_id: String,
    project_id: String,
    workspace: Option<String>,
    runtime: String,
    model: Option<String>,
    input: Option<String>,
    confirmed: bool,
) -> R<SkillExecution> {
    need_yes(confirmed)?;
    let root = project_root(&state, &project_id)?;
    let workspace = match workspace.filter(|w| !w.trim().is_empty()) {
        Some(w) => validate_workspace(&w)?,
        None => root,
    };
    let overrides = harness_overrides(&state.db);
    skills::execute_skill(
        Some(app),
        state.db.clone(),
        state.sessions.clone(),
        &overrides,
        &skill_id,
        &project_id,
        &workspace,
        &runtime,
        model.as_deref().unwrap_or(""),
        input.as_deref().unwrap_or(""),
    )
}

// ---- telemetry ----

#[tauri::command]
pub fn telemetry_summary(state: S) -> TelemetrySummary {
    telemetry::summary(&state.db)
}

#[tauri::command]
pub fn telemetry_metrics(state: S, name: Option<String>, limit: Option<i64>) -> Vec<Metric> {
    telemetry::list_metrics(&state.db, name.as_deref(), limit.unwrap_or(200))
}

#[tauri::command]
pub fn telemetry_prune(state: S, keep: Option<i64>) -> usize {
    telemetry::prune(&state.db, keep.unwrap_or(5000))
}

// ---- diagnostics ----

#[tauri::command]
pub fn diagnostics_run(state: S) -> diagnostics::DiagnosticsReport {
    diagnostics::run(&state.db, &harness_overrides(&state.db))
}

// ---- maintenance + session input ----

#[tauri::command]
pub async fn session_input(state: S<'_>, id: String, text: String) -> R<()> {
    state.sessions.send_input(&id, &text).await
}

#[tauri::command]
pub fn events_prune(state: S, max_rows: Option<i64>) -> usize {
    events::prune(&state.db, max_rows)
}

#[tauri::command]
pub fn audit_prune(state: S, keep: Option<i64>) -> usize {
    audit::prune(&state.db, keep.unwrap_or(5000))
}

#[tauri::command]
pub fn approval_cancel(state: S, id: String) -> R<()> {
    ap::cancel(&state.db, &id, "user").map(|_| ())
}

#[tauri::command]
pub fn permission_check(state: S, permission: String, session_id: String, runtime: String, project_id: String, workspace: String) -> bool {
    let scopes = ap::session_scope_chain(&session_id, &runtime, &project_id, &workspace);
    ap::permission_allowed(&state.db, &permission, &scopes)
}

#[tauri::command]
pub fn verify_summary(state: S, run_id: String) -> R<vf::VerificationSummary> {
    let run = vf::get_run(&state.db, &run_id).ok_or("Verification run not found.")?;
    Ok(vf::summarize(&run))
}

#[tauri::command]
pub fn verify_run_check(app: AppHandle, state: S, project_id: String, spec: vf::CheckSpec, confirmed: bool) -> R<vf::VerificationRun> {
    need_yes(confirmed)?;
    vf::start_single_check(Some(app), state.db.clone(), state.verifications.clone(), &project_id, &project_root(&state, &project_id)?, spec, "", "")
}

// ---- MCP permissions + audit + stdio ----

#[tauri::command]
pub fn mcp_tool_permissions(state: S, server_id: Option<String>) -> Vec<ToolPermission> {
    mcp::list_tool_permissions(&state.db, server_id.as_deref())
}

#[tauri::command]
pub fn mcp_set_tool_permission(state: S, server_id: String, tool_name: String, scope: String, scope_id: Option<String>, allowed: bool, requires_approval: bool) -> R<()> {
    if !ap::PERMISSION_SCOPES.contains(&scope.as_str()) {
        return Err("Unknown permission scope.".into());
    }
    mcp::set_tool_permission(&state.db, &server_id, &tool_name, &scope, scope_id.as_deref().unwrap_or(""), allowed, requires_approval)
}

#[tauri::command]
pub fn mcp_server_permissions(state: S) -> Vec<ServerPermission> {
    mcp::list_server_permissions(&state.db)
}

#[tauri::command]
pub fn mcp_set_server_permission(state: S, server_id: String, scope: String, scope_id: Option<String>, allowed: bool) -> R<()> {
    if !ap::PERMISSION_SCOPES.contains(&scope.as_str()) {
        return Err("Unknown permission scope.".into());
    }
    mcp::set_server_permission(&state.db, &server_id, &scope, scope_id.as_deref().unwrap_or(""), allowed)
}

#[tauri::command]
pub fn mcp_audit(state: S, server_id: Option<String>, limit: Option<i64>) -> Vec<McpAuditEntry> {
    mcp::list_audit(&state.db, server_id.as_deref(), limit.unwrap_or(200))
}

#[derive(Deserialize)]
pub struct CustomStdioInput {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub description: String,
}

#[tauri::command]
pub async fn add_stdio_mcp(state: S<'_>, input: CustomStdioInput) -> R<McpServerInfo> {
    let name = input.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 60 {
        return Err("Server name must be between 1 and 60 characters.".into());
    }
    let command = input.command.trim().to_string();
    if command.is_empty() {
        return Err("A STDIO MCP server needs a command (e.g. npx).".into());
    }
    // env may contain secrets; store only key names in manifest, values stay in the keyring.
    let base_id = slugify(&name);
    let mut id = base_id.clone();
    let mut n = 2;
    while state.db.get_mcp_server(&id).is_some() {
        id = format!("{base_id}-{n}");
        n += 1;
    }
    for (k, v) in &input.env {
        if !k.trim().is_empty() {
            state.secrets.set(&format!("mcp:{id}:env:{k}"), v)?;
        }
    }
    let now = now_ms();
    let server = McpServer {
        id: id.clone(),
        name: name.clone(),
        description: input.description.trim().chars().take(300).collect(),
        source: "custom".into(),
        url: String::new(),
        transport: "stdio".into(),
        publisher: "Custom".into(),
        version: "custom".into(),
        auth: "none".into(),
        enabled: false,
        status: "installed".into(),
        command,
        args_json: serde_json::to_string(&input.args).unwrap_or_else(|_| "[]".into()),
        env_json: "{}".into(),
        checksum: String::new(),
        manifest_json: serde_json::json!({
            "env_keys": input.env.keys().collect::<Vec<_>>(),
        })
        .to_string(),
        created: now,
        updated: now,
    };
    let info = connect_server(&state, server).await;
    Ok(info)
}

// ---- Git actions ----

#[tauri::command]
pub async fn git_branches(state: S<'_>, project_id: String) -> R<Vec<String>> {
    run_git(state.inner(), project_id, |svc| svc.branches()).await
}

#[tauri::command]
pub async fn git_action(state: S<'_>, project_id: String, action: String, arg: String) -> R<String> {
    run_git(state.inner(), project_id, move |svc| svc.action(&action, &arg)).await
}

/// Moves the workspace to a commit after taking a safety snapshot, so Time Machine can always undo it.
#[tauri::command]
pub async fn git_checkout_commit(app: AppHandle, state: S<'_>, project_id: String, sha: String) -> R<String> {
    if !crate::git::is_valid_commit_sha(&sha) {
        return Err("Invalid commit id.".into());
    }
    let root = project_root(&state, &project_id)?;
    let short: String = sha.chars().take(7).collect();
    let db = state.db.clone();
    let snap_root = root.clone();
    let pid = project_id.clone();
    tokio::task::spawn_blocking(move || {
        ck::create_checkpoint(
            Some(&app),
            &db,
            &pid,
            &snap_root,
            &format!("Automatic backup before moving to commit {short}"),
            &["auto".into()],
            "pre_restore",
        )
    })
    .await
    .map_err(|e| format!("Checkpoint task failed: {e}"))??;
    tokio::task::spawn_blocking(move || crate::git::GitService::new(&root).checkout_commit(&sha))
        .await
        .map_err(|e| format!("Git task failed: {e}"))?
}

async fn run_git<F, T>(state: &AppState, project_id: String, f: F) -> R<T>
where
    F: FnOnce(GitService) -> R<T> + Send + 'static,
    T: Send + 'static,
{
    let root = project_root(state, &project_id)?;
    tokio::task::spawn_blocking(move || f(GitService::new(&root)))
        .await
        .map_err(|e| format!("Git task failed: {e}"))?
}

#[tauri::command]
pub async fn git_stage(state: S<'_>, project_id: String, file_path: String) -> R<()> {
    run_git(state.inner(), project_id, move |svc| svc.stage_file(&file_path)).await
}

#[tauri::command]
pub async fn git_unstage(state: S<'_>, project_id: String, file_path: String) -> R<()> {
    run_git(state.inner(), project_id, move |svc| svc.unstage_file(&file_path)).await
}

#[tauri::command]
pub async fn git_discard(state: S<'_>, project_id: String, file_path: String, old_path: Option<String>) -> R<()> {
    run_git(state.inner(), project_id, move |svc| svc.discard_file(&file_path, old_path.as_deref())).await
}

#[tauri::command]
pub async fn git_stage_all(state: S<'_>, project_id: String) -> R<()> {
    run_git(state.inner(), project_id, |svc| svc.stage_all()).await
}

#[tauri::command]
pub async fn git_unstage_all(state: S<'_>, project_id: String) -> R<()> {
    run_git(state.inner(), project_id, |svc| svc.unstage_all()).await
}

#[tauri::command]
pub async fn git_merge(state: S<'_>, project_id: String, branch: String) -> R<String> {
    run_git(state.inner(), project_id, move |svc| svc.merge(&branch)).await
}

#[tauri::command]
pub async fn git_merge_continue(state: S<'_>, project_id: String) -> R<String> {
    run_git(state.inner(), project_id, |svc| svc.merge_continue()).await
}

#[tauri::command]
pub async fn git_merge_abort(state: S<'_>, project_id: String) -> R<String> {
    run_git(state.inner(), project_id, |svc| svc.merge_abort()).await
}

#[tauri::command]
pub async fn git_stash(state: S<'_>, project_id: String) -> R<String> {
    run_git(state.inner(), project_id, |svc| svc.stash_push()).await
}

#[tauri::command]
pub async fn git_stash_pop(state: S<'_>, project_id: String) -> R<String> {
    run_git(state.inner(), project_id, |svc| svc.stash_pop()).await
}

#[tauri::command]
pub async fn search_workspace_text_cmd(state: S<'_>, project_id: String, query: String, limit: Option<u32>) -> R<Vec<crate::files::TextMatch>> {
    let root = project_root(&state, &project_id)?;
    let limit = limit.unwrap_or(60) as usize;
    tokio::task::spawn_blocking(move || crate::files::search_workspace_text(&root, &query, limit))
        .await
        .map_err(|e| format!("Search task failed: {e}"))
}

// ---- GitHub (token lives in the OS keyring) ----

const GITHUB_TOKEN_KEY: &str = "github_token";
const GITHUB_LOGIN_KEY: &str = "github_login";

#[derive(serde::Serialize)]
pub struct GithubAuthStatus {
    connected: bool,
    login: String,
}

#[tauri::command]
pub fn github_token_status(state: S) -> GithubAuthStatus {
    let connected = state
        .secrets
        .get(GITHUB_TOKEN_KEY)
        .ok()
        .flatten()
        .is_some_and(|t| !t.trim().is_empty());
    let login = if connected {
        state.secrets.get(GITHUB_LOGIN_KEY).ok().flatten().unwrap_or_default()
    } else {
        String::new()
    };
    GithubAuthStatus { connected, login }
}

#[tauri::command]
pub async fn github_set_token(state: S<'_>, token: String) -> R<String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("Enter a GitHub token first.".into());
    }
    if token.chars().any(char::is_whitespace) {
        return Err("GitHub tokens cannot contain spaces.".into());
    }
    let login = github::verify_token(&state.http, token).await?;
    state.secrets.set(GITHUB_TOKEN_KEY, token)?;
    // The login is only a display label; failing to store it should not break the token itself.
    let _ = state.secrets.set(GITHUB_LOGIN_KEY, &login);
    Ok(login)
}

#[tauri::command]
pub fn github_clear_token(state: S) -> R<()> {
    let _ = state.secrets.delete(GITHUB_LOGIN_KEY);
    state.secrets.delete(GITHUB_TOKEN_KEY)
}

#[tauri::command]
pub async fn github_overview(state: S<'_>, project_id: String) -> R<github::GithubOverview> {
    let root = project_root(&state, &project_id)?;
    let token = state
        .secrets
        .get(GITHUB_TOKEN_KEY)
        .map_err(|e| format!("Keyring unavailable: {e}"))?
        .filter(|t| !t.trim().is_empty())
        .ok_or_else(|| "Add a GitHub token first.".to_string())?;
    github::fetch_overview(&state.http, &root, &token).await
}
