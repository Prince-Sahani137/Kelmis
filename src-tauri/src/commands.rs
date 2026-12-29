//! Commands for the newer modules. Paths always come from the saved project, never from the webview.
use super::*;
use crate::{approvals as ap, audit, checkpoints as ck, events, sessions as ss, tasks as tk, terminal as term, verify as vf, worktrees as wt};

type S<'a> = State<'a, AppState>;
type R<T> = Result<T, String>;

// running stuff on your machine needs a clear yes first, no sneaky runs
fn need_yes(confirmed: bool) -> R<()> {
    if confirmed { Ok(()) } else { Err("Confirm this action first.".into()) }
}

// ---- terminal ----
#[tauri::command]
pub async fn terminal_start(app: AppHandle, state: S<'_>, project_id: String, cwd: Option<String>, rows: Option<u16>, cols: Option<u16>) -> R<term::TerminalInfo> {
    let root = project_root(&state, &project_id)?;
    term::start_terminal(Some(app), state.db.clone(), state.terminals.clone(), &project_id, &root, cwd.as_deref(), None, rows, cols)
}
#[tauri::command]
pub fn terminal_list(state: S) -> Vec<term::TerminalInfo> { term::list_terminals(&state.db, &state.terminals) }
#[tauri::command]
pub fn terminal_history(state: S, id: String) -> R<String> { state.terminals.history(&id) }
#[tauri::command]
pub fn terminal_write(state: S, id: String, data: String) -> R<()> { state.terminals.write_input(&id, &data) }
#[tauri::command]
pub fn terminal_resize(state: S, id: String, rows: u16, cols: u16) -> R<()> { state.terminals.resize(&id, rows, cols) }
#[tauri::command]
pub fn terminal_interrupt(state: S, id: String) -> R<()> { state.terminals.interrupt(&id) }
#[tauri::command]
pub fn terminal_close(state: S, id: String) -> R<()> { state.terminals.terminate(&id)?; state.terminals.remove(&id) }

// ---- tasks ----
#[tauri::command]
pub fn task_list(state: S, project_id: Option<String>) -> Vec<tk::Task> { tk::list_tasks(&state.db, project_id.as_deref()) }
#[tauri::command]
pub fn task_create(state: S, mut input: tk::TaskInput) -> R<tk::Task> {
    input.requires_approval = Some(true); // every agent run gets approved, house rule
    tk::create_task(&state.db, input)
}
#[tauri::command]
pub fn task_update(state: S, id: String, mut patch: tk::TaskUpdate) -> R<tk::Task> {
    patch.requires_approval = Some(true);
    tk::update_task(&state.db, &id, patch)
}
#[tauri::command]
pub fn task_delete(state: S, id: String) -> R<()> { tk::delete_task(&state.db, &id) }
#[tauri::command]
pub fn task_depend(state: S, id: String, on: String, add: bool) -> R<tk::Task> {
    if add { tk::add_dependency(&state.db, &id, &on) } else { tk::remove_dependency(&state.db, &id, &on) }
}
#[tauri::command]
pub fn task_action(app: AppHandle, state: S, id: String, action: String) -> R<tk::Task> {
    let run = match action.as_str() {
        "queue" => tk::queue_task,
        "pause" => tk::pause_task,
        "resume" => tk::resume_task,
        "retry" => tk::retry_task,
        "cancel" => tk::cancel_task,
        _ => return Err("Unknown task action.".into()),
    };
    // cancelling a task should also stop its agent, not leave it freelancing
    if let Some(task) = tk::get_task(&state.db, &id).filter(|t| action == "cancel" && !t.session_id.is_empty()) {
        let _ = ss::stop_session(Some(&app), &state.db, &state.sessions, &task.session_id);
    }
    run(Some(&app), &state.db, &id)
}
#[tauri::command]
pub fn task_history(state: S, id: String) -> Vec<tk::SchedulerDecision> { tk::task_history(&state.db, &id) }

#[tauri::command]
pub async fn scheduler_tick(app: AppHandle, state: S<'_>) -> R<Vec<tk::SchedulerDecision>> {
    // close out tasks whose agent already finished, otherwise they "run" forever
    for task in tk::list_tasks(&state.db, None).into_iter().filter(|t| t.status == "running") {
        let status = match ss::get_session(&state.db, &task.session_id).map(|s| s.state) {
            Some(s) if s == "completed" => "completed",
            Some(s) if s == "failed" || s == "stopped" || s == "disconnected" => "failed",
            _ => continue,
        };
        tk::set_task_status(Some(&app), &state.db, &task.id, status, "agent session ended")?;
    }
    let overrides = harness_overrides(&state.db);
    let available = |id: &str| AgentHarness::from_id(id).is_some_and(|h| agents::resolve_executable(h, overrides.get(h.id()).map(|s| s.as_str())).is_some());
    Ok(tk::tick_with(Some(&app), &state.db, 2, available, |task| {
        let root = project_root(&state, &task.project_id)?;
        let request = serde_json::from_value(serde_json::json!({
            "project_id": task.project_id, "workspace": root, "runtime": task.assigned_agent,
            "prompt": if task.description.trim().is_empty() { &task.title } else { &task.description },
        }))
        .map_err(|e| e.to_string())?;
        ss::start_session(Some(app.clone()), state.db.clone(), state.sessions.clone(), &overrides, request).map(|s| s.id)
    }))
}

// ---- worktrees ----
#[tauri::command]
pub fn worktree_list(state: S, project_id: Option<String>) -> Vec<wt::Worktree> { wt::list_worktrees(&state.db, project_id.as_deref()) }
#[tauri::command]
pub fn worktree_create(app: AppHandle, state: S, project_id: String, branch: String, base_ref: String) -> R<wt::Worktree> {
    wt::create_worktree(Some(&app), &state.db, &project_id, &project_root(&state, &project_id)?, &branch, &base_ref, "")
}
#[tauri::command]
pub fn worktree_inspect(state: S, id: String) -> R<wt::WorktreeStatus> { wt::inspect_worktree(&state.db, &id) }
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
pub fn conflict_resolve(state: S, id: String) -> R<()> { wt::resolve_conflict(&state.db, &id) }

// ---- checkpoints ----
#[tauri::command]
pub fn checkpoint_list(state: S, project_id: Option<String>) -> Vec<ck::Checkpoint> { ck::list_checkpoints(&state.db, project_id.as_deref()) }
#[tauri::command]
pub fn checkpoint_create(app: AppHandle, state: S, project_id: String, description: String, tags: Vec<String>) -> R<ck::Checkpoint> {
    ck::create_checkpoint(Some(&app), &state.db, &project_id, &project_root(&state, &project_id)?, &description, &tags, "manual")
}
#[tauri::command]
pub fn checkpoint_plan(state: S, project_id: String, id: String) -> R<ck::RestorePlan> {
    ck::plan_restore(&state.db, &id, &project_root(&state, &project_id)?)
}
#[tauri::command]
pub fn checkpoint_restore(app: AppHandle, state: S, project_id: String, id: String, plan_hash: String, confirmed: bool) -> R<ck::RestoreResult> {
    ck::apply_restore(Some(&app), &state.db, &ck::base_dir()?, &project_id, &id, &project_root(&state, &project_id)?, &plan_hash, confirmed)
}
#[tauri::command]
pub fn checkpoint_delete(state: S, id: String) -> R<()> { ck::delete_checkpoint(&state.db, &ck::base_dir()?, &id) }

// ---- verification ----
#[tauri::command]
pub fn verify_profiles(state: S, project_id: Option<String>) -> Vec<vf::VerificationProfile> { vf::list_profiles(&state.db, project_id.as_deref()) }
#[tauri::command]
pub fn verify_save_profile(state: S, id: Option<String>, project_id: String, name: String, description: String, checks: Vec<vf::CheckSpec>) -> R<vf::VerificationProfile> {
    vf::save_profile(&state.db, id.as_deref(), &project_id, &name, &description, &checks)
}
#[tauri::command]
pub fn verify_delete_profile(state: S, id: String) -> R<()> { vf::delete_profile(&state.db, &id) }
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
pub fn verify_runs(state: S, project_id: Option<String>) -> Vec<vf::VerificationRun> { vf::list_runs(&state.db, project_id.as_deref(), 100) }
#[tauri::command]
pub fn verify_cancel(app: AppHandle, state: S, run_id: String) -> R<()> { vf::cancel_run(Some(&app), &state.db, &state.verifications, &run_id) }

// ---- security + history ----
#[tauri::command]
pub fn permission_list(state: S) -> Vec<ap::PermissionGrant> { ap::list_permissions(&state.db) }
#[tauri::command]
pub fn permission_set(state: S, scope: String, scope_id: String, permission: String, granted: bool) -> R<()> {
    ap::set_permission(&state.db, &scope, &scope_id, &permission, granted)
}
#[tauri::command]
pub fn approval_history(state: S) -> Vec<ap::Approval> { ap::list_history(&state.db, 200) }
#[tauri::command]
pub fn audit_list(state: S, query: audit::AuditQuery) -> Vec<audit::AuditEntry> { audit::list(&state.db, &query) }
#[tauri::command]
pub fn events_since(state: S, cursor: i64, project_id: Option<String>, session_id: Option<String>) -> Vec<events::AppEvent> {
    events::list_since(&state.db, cursor, project_id.as_deref(), session_id.as_deref(), 500)
}
#[tauri::command]
pub fn events_replay(state: S, project_id: Option<String>, session_id: Option<String>, from_ts: Option<i64>, to_ts: Option<i64>) -> Vec<events::AppEvent> {
    events::replay(&state.db, project_id.as_deref(), session_id.as_deref(), from_ts, to_ts, None, 1000)
}
