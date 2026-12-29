use crate::agents::AgentHarness;
use crate::approvals::{self, ApprovalInput};
use crate::db::Database;
use crate::events;
use crate::security::now_ms;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use tauri::AppHandle;

pub const TASK_STATUSES: &[&str] = &[
    "draft", "queued", "ready", "running", "waiting_approval", "blocked", "completed", "failed", "cancelled",
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Task {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub description: String,
    pub assigned_agent: String,
    pub session_id: String,
    pub priority: i64,
    pub status: String,
    pub created: i64,
    pub updated: i64,
    pub started: Option<i64>,
    pub ended: Option<i64>,
    pub retry_count: i64,
    pub max_retries: i64,
    pub error: String,
    pub verification_status: String,
    pub related_files: Vec<String>,
    pub parent_id: String,
    pub requires_approval: bool,
    pub permission_profile: String,
    pub last_decision: String,
    pub dependencies: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TaskInput {
    #[serde(default)]
    pub project_id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub assigned_agent: String,
    #[serde(default)]
    pub priority: i64,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub max_retries: i64,
    #[serde(default)]
    pub related_files: Vec<String>,
    #[serde(default)]
    pub parent_id: String,
    #[serde(default)]
    pub requires_approval: Option<bool>,
    #[serde(default)]
    pub permission_profile: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TaskUpdate {
    pub title: Option<String>,
    pub description: Option<String>,
    pub assigned_agent: Option<String>,
    pub priority: Option<i64>,
    pub max_retries: Option<i64>,
    pub related_files: Option<Vec<String>>,
    pub parent_id: Option<String>,
    pub requires_approval: Option<bool>,
    pub permission_profile: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SchedulerDecision {
    pub id: i64,
    pub ts: i64,
    pub task_id: String,
    pub decision: String,
    pub reason: String,
}

fn row_to_task(r: &rusqlite::Row<'_>) -> rusqlite::Result<Task> {
    let files: String = r.get(14)?;
    Ok(Task {
        id: r.get(0)?,
        project_id: r.get(1)?,
        title: r.get(2)?,
        description: r.get(3)?,
        assigned_agent: r.get(4)?,
        session_id: r.get(5)?,
        priority: r.get(6)?,
        status: r.get(7)?,
        created: r.get(8)?,
        updated: r.get(9)?,
        started: r.get(10)?,
        ended: r.get(11)?,
        retry_count: r.get(12)?,
        max_retries: r.get(13)?,
        related_files: serde_json::from_str(&files).unwrap_or_default(),
        error: r.get(15)?,
        verification_status: r.get(16)?,
        parent_id: r.get(17)?,
        requires_approval: r.get::<_, i64>(18)? != 0,
        permission_profile: r.get(19)?,
        last_decision: r.get(20)?,
        dependencies: Vec::new(),
    })
}

const TASK_COLS: &str = "id, project_id, title, description, assigned_agent, session_id, priority, status, created, updated, started, ended, retry_count, max_retries, related_files_json, error, verification_status, parent_id, requires_approval, permission_profile, last_decision";

fn with_deps(db: &Database, mut task: Task) -> Task {
    task.dependencies = dependencies_of(db, &task.id);
    task
}

pub fn get_task(db: &Database, id: &str) -> Option<Task> {
    use rusqlite::OptionalExtension;
    let task = db
        .query(|conn| conn.query_row(&format!("SELECT {TASK_COLS} FROM tasks WHERE id = ?"), params![id], row_to_task).optional())
        .ok()
        .flatten()?;
    Some(with_deps(db, task))
}

pub fn list_tasks(db: &Database, project_id: Option<&str>) -> Vec<Task> {
    let rows = db
        .query(|conn| {
            let (sql, args): (String, Vec<String>) = match project_id.filter(|s| !s.trim().is_empty()) {
                Some(p) => (
                    format!("SELECT {TASK_COLS} FROM tasks WHERE project_id = ? ORDER BY priority DESC, created ASC"),
                    vec![p.to_string()],
                ),
                None => (format!("SELECT {TASK_COLS} FROM tasks ORDER BY priority DESC, created ASC"), vec![]),
            };
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), row_to_task)?;
            Ok(rows.filter_map(|r| r.ok()).collect::<Vec<_>>())
        })
        .unwrap_or_default();
    rows.into_iter().map(|t| with_deps(db, t)).collect()
}

pub fn dependencies_of(db: &Database, task_id: &str) -> Vec<String> {
    db.query(|conn| {
        let mut stmt = conn.prepare("SELECT depends_on FROM task_dependencies WHERE task_id = ? ORDER BY depends_on")?;
        let rows = stmt.query_map(params![task_id], |r| r.get::<_, String>(0))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

pub fn dependents_of(db: &Database, task_id: &str) -> Vec<String> {
    db.query(|conn| {
        let mut stmt = conn.prepare("SELECT task_id FROM task_dependencies WHERE depends_on = ? ORDER BY task_id")?;
        let rows = stmt.query_map(params![task_id], |r| r.get::<_, String>(0))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

fn all_edges(db: &Database) -> HashMap<String, Vec<String>> {
    db.query(|conn| {
        let mut stmt = conn.prepare("SELECT task_id, depends_on FROM task_dependencies")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        for row in rows.flatten() {
            map.entry(row.0).or_default().push(row.1);
        }
        Ok(map)
    })
    .unwrap_or_default()
}

/// True when adding `task -> depends_on` would create a cycle (including self-dependency).
pub fn would_create_cycle(db: &Database, task_id: &str, depends_on: &str) -> bool {
    if task_id == depends_on {
        return true;
    }
    let edges = all_edges(db);
    let mut stack = vec![depends_on.to_string()];
    let mut seen = HashSet::new();
    while let Some(node) = stack.pop() {
        if node == task_id {
            return true;
        }
        if !seen.insert(node.clone()) {
            continue;
        }
        if let Some(next) = edges.get(&node) {
            stack.extend(next.iter().cloned());
        }
    }
    false
}

fn validate_agent(agent: &str) -> Result<(), String> {
    let a = agent.trim();
    if a.is_empty() || AgentHarness::from_id(a).is_some() {
        return Ok(());
    }
    Err(format!("Unknown agent runtime: {a}"))
}

pub fn create_task(db: &Database, input: TaskInput) -> Result<Task, String> {
    let title = input.title.trim().to_string();
    if title.is_empty() || title.chars().count() > 200 {
        return Err("Task title must be between 1 and 200 characters.".into());
    }
    if input.description.chars().count() > 20_000 {
        return Err("Task description is too long (limit 20,000 characters).".into());
    }
    validate_agent(&input.assigned_agent)?;
    let project_id = input.project_id.trim();
    if !project_id.is_empty() && db.get_project(project_id).is_none() {
        return Err("Project not found.".into());
    }
    let id = uuid::Uuid::new_v4().to_string();
    let now = now_ms();
    let requires_approval = input.requires_approval.unwrap_or(true);
    let files_json = serde_json::to_string(&input.related_files).unwrap_or_else(|_| "[]".into());
    db.tx(|tx| {
        for dep in &input.dependencies {
            if !dep.trim().is_empty() && tx.query_row("SELECT 1 FROM tasks WHERE id = ?", params![dep], |_| Ok(())).is_err() {
                return Err(rusqlite::Error::InvalidParameterName(format!("Unknown dependency task: {dep}")));
            }
        }
        tx.execute(
            "INSERT INTO tasks(id, project_id, title, description, assigned_agent, priority, status, created, updated, max_retries, related_files_json, parent_id, requires_approval, permission_profile)
             VALUES(?, ?, ?, ?, ?, ?, 'draft', ?, ?, ?, ?, ?, ?, ?)",
            params![
                id,
                project_id,
                title,
                input.description.trim(),
                input.assigned_agent.trim(),
                input.priority,
                now,
                now,
                input.max_retries.clamp(0, 10),
                files_json,
                input.parent_id.trim(),
                if requires_approval { 1 } else { 0 },
                if input.permission_profile.trim().is_empty() { "standard" } else { input.permission_profile.trim() },
            ],
        )?;
        for dep in &input.dependencies {
            let dep = dep.trim();
            if !dep.is_empty() {
                tx.execute("INSERT OR IGNORE INTO task_dependencies(task_id, depends_on) VALUES(?, ?)", params![id, dep])?;
            }
        }
        Ok(())
    })?;
    // Reject cycles after insert; the transaction already committed only if the graph is valid below.
    for dep in &input.dependencies {
        if !dep.trim().is_empty() && would_create_cycle(db, &id, dep.trim()) {
            let _ = db.query(|c| Ok(c.execute("DELETE FROM tasks WHERE id = ?", params![id])?));
            return Err("That dependency would create a cycle in the task graph.".into());
        }
    }
    events::emit(None, db, "task.created", project_id, "", json!({"task_id": id, "title": title}));
    log_decision(db, &id, "created", "draft");
    get_task(db, &id).ok_or_else(|| "Task was not saved.".into())
}

pub fn update_task(db: &Database, id: &str, patch: TaskUpdate) -> Result<Task, String> {
    let task = get_task(db, id).ok_or_else(|| "Task not found.".to_string())?;
    if matches!(task.status.as_str(), "running" | "completed" | "cancelled") {
        return Err(format!("Tasks that are {} cannot be edited; clone or create a new one.", task.status));
    }
    let title = patch.title.map(|t| t.trim().to_string()).unwrap_or(task.title.clone());
    if title.is_empty() || title.chars().count() > 200 {
        return Err("Task title must be between 1 and 200 characters.".into());
    }
    let description = patch.description.unwrap_or(task.description.clone());
    let assigned_agent = patch.assigned_agent.unwrap_or(task.assigned_agent.clone());
    validate_agent(&assigned_agent)?;
    let priority = patch.priority.unwrap_or(task.priority);
    let max_retries = patch.max_retries.unwrap_or(task.max_retries).clamp(0, 10);
    let related_files = patch.related_files.unwrap_or(task.related_files.clone());
    let parent_id = patch.parent_id.unwrap_or(task.parent_id.clone());
    if parent_id == id {
        return Err("A task cannot be its own parent.".into());
    }
    let requires_approval = patch.requires_approval.unwrap_or(task.requires_approval);
    let permission_profile = patch.permission_profile.unwrap_or(task.permission_profile.clone());
    let files_json = serde_json::to_string(&related_files).unwrap_or_else(|_| "[]".into());
    db.query(|conn| {
        conn.execute(
            "UPDATE tasks SET title = ?, description = ?, assigned_agent = ?, priority = ?, max_retries = ?, related_files_json = ?, parent_id = ?, requires_approval = ?, permission_profile = ?, updated = ? WHERE id = ?",
            params![title, description.trim(), assigned_agent.trim(), priority, max_retries, files_json, parent_id.trim(), if requires_approval { 1 } else { 0 }, permission_profile.trim(), now_ms(), id],
        )?;
        Ok(())
    })?;
    events::emit(None, db, "task.updated", &task.project_id, "", json!({"task_id": id}));
    get_task(db, id).ok_or_else(|| "Task not found.".into())
}

pub fn delete_task(db: &Database, id: &str) -> Result<(), String> {
    let task = get_task(db, id).ok_or_else(|| "Task not found.".to_string())?;
    if task.status == "running" {
        return Err("Cancel a running task before deleting it.".into());
    }
    let dependents = dependents_of(db, id);
    if !dependents.is_empty() {
        return Err(format!("Task has dependents ({}); remove those dependencies first.", dependents.join(", ")));
    }
    db.query(|conn| {
        conn.execute("DELETE FROM tasks WHERE id = ?", params![id])?;
        Ok(())
    })?;
    events::emit(None, db, "task.deleted", &task.project_id, "", json!({"task_id": id}));
    Ok(())
}

pub fn add_dependency(db: &Database, task_id: &str, depends_on: &str) -> Result<Task, String> {
    if task_id == depends_on {
        return Err("A task cannot depend on itself.".into());
    }
    let task = get_task(db, task_id).ok_or_else(|| "Task not found.".to_string())?;
    let dep = get_task(db, depends_on).ok_or_else(|| "Dependency task not found.".to_string())?;
    if task.project_id != dep.project_id {
        return Err("Dependencies must be within the same project.".into());
    }
    if task.status == "running" {
        return Err("Cannot change dependencies of a running task.".into());
    }
    if would_create_cycle(db, task_id, depends_on) {
        return Err("That dependency would create a cycle in the task graph.".into());
    }
    db.query(|conn| {
        conn.execute("INSERT OR IGNORE INTO task_dependencies(task_id, depends_on) VALUES(?, ?)", params![task_id, depends_on])?;
        conn.execute("UPDATE tasks SET updated = ? WHERE id = ?", params![now_ms(), task_id])?;
        Ok(())
    })?;
    recompute_readiness(db);
    get_task(db, task_id).ok_or_else(|| "Task not found.".into())
}

pub fn remove_dependency(db: &Database, task_id: &str, depends_on: &str) -> Result<Task, String> {
    db.query(|conn| {
        conn.execute("DELETE FROM task_dependencies WHERE task_id = ? AND depends_on = ?", params![task_id, depends_on])?;
        conn.execute("UPDATE tasks SET updated = ? WHERE id = ?", params![now_ms(), task_id])?;
        Ok(())
    })?;
    recompute_readiness(db);
    get_task(db, task_id).ok_or_else(|| "Task not found.".into())
}

// verify run finished, stick the result on the task
pub fn update_verification_status(db: &Database, id: &str, status: &str) -> Result<(), String> {
    db.query(|conn| {
        conn.execute("UPDATE tasks SET verification_status = ?, updated = ? WHERE id = ?", params![status, now_ms(), id])?;
        Ok(())
    })
}

pub fn log_decision(db: &Database, task_id: &str, decision: &str, reason: &str) {
    let _ = db.query(|conn| {
        conn.execute("INSERT INTO scheduler_log(ts, task_id, decision, reason) VALUES(?, ?, ?, ?)", params![now_ms(), task_id, decision, reason])?;
        Ok(())
    });
}

pub fn task_history(db: &Database, task_id: &str) -> Vec<SchedulerDecision> {
    db.query(|conn| {
        let mut stmt = conn.prepare("SELECT id, ts, task_id, decision, reason FROM scheduler_log WHERE task_id = ? ORDER BY id ASC")?;
        let rows = stmt.query_map(params![task_id], |r| {
            Ok(SchedulerDecision { id: r.get(0)?, ts: r.get(1)?, task_id: r.get(2)?, decision: r.get(3)?, reason: r.get(4)? })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

pub fn recent_decisions(db: &Database, limit: i64) -> Vec<SchedulerDecision> {
    db.query(|conn| {
        let mut stmt = conn.prepare("SELECT id, ts, task_id, decision, reason FROM scheduler_log ORDER BY id DESC LIMIT ?")?;
        let rows = stmt.query_map(params![limit.clamp(1, 500)], |r| {
            Ok(SchedulerDecision { id: r.get(0)?, ts: r.get(1)?, task_id: r.get(2)?, decision: r.get(3)?, reason: r.get(4)? })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

/// Pure readiness evaluation: maps task id -> (new_status, reason). Failed/cancelled prerequisites block dependents.
pub fn evaluate_readiness(tasks: &[Task], deps: &HashMap<String, Vec<String>>) -> HashMap<String, (String, String)> {
    let by_id: HashMap<&str, &Task> = tasks.iter().map(|t| (t.id.as_str(), t)).collect();
    let mut out = HashMap::new();
    for task in tasks {
        if matches!(task.status.as_str(), "draft" | "running" | "waiting_approval" | "completed" | "failed" | "cancelled") {
            continue;
        }
        let empty = Vec::new();
        let prerequisites = deps.get(&task.id).unwrap_or(&empty);
        let mut failed_reason: Option<String> = None;
        let mut waiting_reason: Option<String> = None;
        for dep_id in prerequisites {
            let Some(dep) = by_id.get(dep_id.as_str()) else {
                failed_reason = Some(format!("dependency {dep_id} is missing"));
                break;
            };
            match dep.status.as_str() {
                "completed" => {}
                "failed" | "cancelled" => {
                    failed_reason = Some(format!("dependency '{}' {}", dep.title, dep.status));
                    break;
                }
                other => {
                    if waiting_reason.is_none() {
                        waiting_reason = Some(format!("waiting on '{}' ({other})", dep.title));
                    }
                }
            }
        }
        let next = if let Some(reason) = failed_reason {
            ("blocked".to_string(), reason)
        } else if let Some(reason) = waiting_reason {
            ("blocked".to_string(), reason)
        } else {
            ("ready".to_string(), "all dependencies satisfied".to_string())
        };
        if next.0 != task.status || next.1 != task.last_decision {
            out.insert(task.id.clone(), next);
        }
    }
    out
}

/// Recomputes queued/blocked -> ready/blocked for every non-terminal task.
pub fn recompute_readiness(db: &Database) -> Vec<(String, String, String)> {
    let tasks = list_tasks(db, None);
    let deps = all_edges(db);
    let updates = evaluate_readiness(&tasks, &deps);
    let mut changed = Vec::new();
    for (task_id, (status, reason)) in updates {
        let _ = db.query(|conn| {
            conn.execute(
                "UPDATE tasks SET status = ?, last_decision = ?, updated = ? WHERE id = ? AND status IN ('queued', 'ready', 'blocked')",
                params![status, reason, now_ms(), task_id],
            )?;
            Ok(())
        });
        if let Some(task) = get_task(db, &task_id) {
            events::emit(None, db, "task.status", &task.project_id, &task.session_id, json!({"task_id": task_id, "status": status, "reason": reason}));
        }
        changed.push((task_id, status, reason));
    }
    changed
}

pub fn set_task_status(app: Option<&AppHandle>, db: &Database, id: &str, status: &str, reason: &str) -> Result<Task, String> {
    if !TASK_STATUSES.contains(&status) {
        return Err(format!("Unknown task status: {status}"));
    }
    let task = get_task(db, id).ok_or_else(|| "Task not found.".to_string())?;
    let now = now_ms();
    let ended = matches!(status, "completed" | "failed" | "cancelled").then_some(now);
    let started = (status == "running").then_some(now);
    db.query(|conn| {
        conn.execute(
            "UPDATE tasks SET status = ?, last_decision = ?, updated = ?, ended = COALESCE(?, ended), started = COALESCE(?, started) WHERE id = ?",
            params![status, reason, now, ended, started, id],
        )?;
        Ok(())
    })?;
    log_decision(db, id, status, reason);
    events::emit(app, db, "task.status", &task.project_id, &task.session_id, json!({"task_id": id, "status": status, "reason": reason}));
    if matches!(status, "failed" | "completed" | "cancelled") {
        recompute_readiness(db);
    }
    get_task(db, id).ok_or_else(|| "Task not found.".into())
}

pub fn queue_task(app: Option<&AppHandle>, db: &Database, id: &str) -> Result<Task, String> {
    let task = get_task(db, id).ok_or_else(|| "Task not found.".to_string())?;
    if !matches!(task.status.as_str(), "draft" | "blocked" | "failed" | "cancelled") {
        return Err(format!("Task is {} and cannot be queued right now.", task.status));
    }
    if task.status == "failed" && task.retry_count >= task.max_retries {
        return Err("Retry limit reached for this task.".into());
    }
    set_task_status(app, db, id, "queued", "queued by user")?;
    recompute_readiness(db);
    get_task(db, id).ok_or_else(|| "Task not found.".into())
}

pub fn pause_task(app: Option<&AppHandle>, db: &Database, id: &str) -> Result<Task, String> {
    let task = get_task(db, id).ok_or_else(|| "Task not found.".to_string())?;
    if !matches!(task.status.as_str(), "ready" | "queued" | "blocked") {
        return Err(format!("Only waiting tasks can be paused (this one is {}).", task.status));
    }
    set_task_status(app, db, id, "blocked", "paused by user")
}

pub fn resume_task(app: Option<&AppHandle>, db: &Database, id: &str) -> Result<Task, String> {
    let task = get_task(db, id).ok_or_else(|| "Task not found.".to_string())?;
    if task.last_decision != "paused by user" && task.status != "waiting_approval" {
        return Err("Task is not paused.".into());
    }
    set_task_status(app, db, id, "queued", "resumed by user")?;
    recompute_readiness(db);
    get_task(db, id).ok_or_else(|| "Task not found.".into())
}

/// Manual retry, bounded by max_retries. Never loops on its own.
pub fn retry_task(app: Option<&AppHandle>, db: &Database, id: &str) -> Result<Task, String> {
    let task = get_task(db, id).ok_or_else(|| "Task not found.".to_string())?;
    if task.status != "failed" {
        return Err("Only failed tasks can be retried.".into());
    }
    if task.retry_count >= task.max_retries {
        return Err("Retry limit reached for this task.".into());
    }
    db.query(|conn| {
        conn.execute(
            "UPDATE tasks SET retry_count = retry_count + 1, error = '', ended = NULL, session_id = '', status = 'queued', last_decision = 'retry requested', updated = ? WHERE id = ?",
            params![now_ms(), id],
        )?;
        Ok(())
    })?;
    log_decision(db, id, "retry", &format!("attempt {}", task.retry_count + 1));
    recompute_readiness(db);
    let _ = app;
    get_task(db, id).ok_or_else(|| "Task not found.".into())
}

pub fn cancel_task(app: Option<&AppHandle>, db: &Database, id: &str) -> Result<Task, String> {
    set_task_status(app, db, id, "cancelled", "cancelled by user")
}

pub fn assign_task(db: &Database, id: &str, agent: &str) -> Result<Task, String> {
    validate_agent(agent)?;
    update_task(db, id, TaskUpdate {
        title: None,
        description: None,
        assigned_agent: Some(agent.trim().to_string()),
        priority: None,
        max_retries: None,
        related_files: None,
        parent_id: None,
        requires_approval: None,
        permission_profile: None,
    })
}

/// Deterministic approval binding for dispatching a task. Same task + runtime + prompt = same hash.
pub fn dispatch_approval_input(task: &Task) -> ApprovalInput {
    ApprovalInput {
        session_id: String::new(),
        project_id: task.project_id.clone(),
        action: "task.dispatch".into(),
        executable: String::new(),
        args: vec![],
        cwd: String::new(),
        target_paths: task.related_files.clone(),
        permissions: vec!["agent.run".into()],
        params: json!({"task_id": task.id, "runtime": task.assigned_agent, "prompt": task.description}),
        explanation: format!("Run task \"{}\" with {}", task.title, task.assigned_agent),
        ttl_ms: None,
    }
}

fn claim_task(db: &Database, task_id: &str) -> bool {
    db.query(|conn| {
        Ok(conn.execute(
            "UPDATE tasks SET status = 'running', started = ?, updated = ?, last_decision = 'dispatched' WHERE id = ? AND status = 'ready'",
            params![now_ms(), now_ms(), task_id],
        )? == 1)
    })
    .unwrap_or(false)
}

fn task_approval_pending(db: &Database, task: &Task) -> bool {
    let input = dispatch_approval_input(task);
    let hash = approvals::action_hash(&input);
    approvals::expire_stale(db);
    db.query(|conn| {
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM approvals WHERE action_hash = ? AND status = 'pending' AND expires > ?",
            params![hash, now_ms()],
            |r| r.get(0),
        )?;
        Ok(count > 0)
    })
    .unwrap_or(false)
}

/// Core scheduler loop. `runtime_available` and `dispatch` are injected so tests can run without real CLIs.
pub fn tick_with<F>(
    app: Option<&AppHandle>,
    db: &Database,
    max_concurrency: usize,
    mut runtime_available: impl FnMut(&str) -> bool,
    mut dispatch: F,
) -> Vec<SchedulerDecision>
where
    F: FnMut(&Task) -> Result<String, String>,
{
    // approved tasks go back in line, before this they waited forever fr
    for task in list_tasks(db, None).into_iter().filter(|t| t.status == "waiting_approval") {
        if approvals::has_approved_action(db, &dispatch_approval_input(&task)) {
            let _ = db.query(|conn| {
                conn.execute("UPDATE tasks SET status = 'ready', updated = ? WHERE id = ?", params![now_ms(), task.id])?;
                Ok(())
            });
        }
    }
    recompute_readiness(db);
    approvals::expire_stale(db);
    let max_concurrency = max_concurrency.clamp(1, 16);
    let mut running = list_tasks(db, None).iter().filter(|t| t.status == "running").count();
    let mut decisions = Vec::new();
    let candidates: Vec<Task> = list_tasks(db, None)
        .into_iter()
        .filter(|t| t.status == "ready")
        .collect();
    for task in candidates {
        if running >= max_concurrency {
            log_decision(db, &task.id, "deferred", "concurrency limit reached");
            decisions.push(SchedulerDecision { id: 0, ts: now_ms(), task_id: task.id.clone(), decision: "deferred".into(), reason: "concurrency limit reached".into() });
            continue;
        }
        if task.assigned_agent.trim().is_empty() {
            let reason = "no agent runtime assigned";
            let _ = db.query(|conn| {
                conn.execute("UPDATE tasks SET last_decision = ?, updated = ? WHERE id = ? AND status = 'ready'", params![reason, now_ms(), task.id])?;
                Ok(())
            });
            log_decision(db, &task.id, "skipped", reason);
            continue;
        }
        if !runtime_available(&task.assigned_agent) {
            let reason = format!("runtime {} is not available", task.assigned_agent);
            let _ = db.query(|conn| {
                conn.execute("UPDATE tasks SET last_decision = ?, updated = ? WHERE id = ? AND status = 'ready'", params![reason, now_ms(), task.id])?;
                Ok(())
            });
            log_decision(db, &task.id, "skipped", &reason);
            continue;
        }
        if task.requires_approval {
            let input = dispatch_approval_input(&task);
            if approvals::has_approved_action(db, &input) {
                // no valid approval = no run, period
                if let Err(reason) = approvals::verify_and_consume(db, &input) {
                    log_decision(db, &task.id, "skipped", &reason);
                    continue;
                }
            } else {
                if !task_approval_pending(db, &task) {
                    let _ = approvals::create(db, input);
                    let _ = db.query(|conn| {
                        conn.execute("UPDATE tasks SET status = 'waiting_approval', last_decision = 'awaiting approval', updated = ? WHERE id = ? AND status = 'ready'", params![now_ms(), task.id])?;
                        Ok(())
                    });
                    log_decision(db, &task.id, "waiting_approval", "explicit user approval required");
                    events::emit(app, db, "approval.requested", &task.project_id, "", json!({"task_id": task.id, "action": "task.dispatch"}));
                }
                continue;
            }
        }
        // Double-check status right before claiming so a concurrent tick can never dispatch twice.
        if !claim_task(db, &task.id) {
            log_decision(db, &task.id, "skipped", "already claimed");
            continue;
        }
        match dispatch(&task) {
            Ok(session_id) => {
                let _ = db.query(|conn| {
                    conn.execute("UPDATE tasks SET session_id = ?, updated = ? WHERE id = ?", params![session_id, now_ms(), task.id])?;
                    Ok(())
                });
                log_decision(db, &task.id, "dispatched", &format!("session {session_id}"));
                events::emit(app, db, "task.started", &task.project_id, &session_id, json!({"task_id": task.id, "runtime": task.assigned_agent}));
                decisions.push(SchedulerDecision { id: 0, ts: now_ms(), task_id: task.id.clone(), decision: "dispatched".into(), reason: session_id });
                running += 1;
            }
            Err(e) => {
                let clean = crate::security::redact_secrets(&e);
                let _ = db.query(|conn| {
                    conn.execute("UPDATE tasks SET status = 'failed', error = ?, ended = ?, last_decision = ?, updated = ? WHERE id = ?", params![clean, now_ms(), clean, now_ms(), task.id])?;
                    Ok(())
                });
                log_decision(db, &task.id, "dispatch_failed", &clean);
                events::emit(app, db, "task.failed", &task.project_id, "", json!({"task_id": task.id, "error": clean}));
                recompute_readiness(db);
            }
        }
    }
    decisions
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn task_input(title: &str) -> TaskInput {
        TaskInput {
            project_id: "".into(),
            title: title.into(),
            description: format!("do {title}"),
            assigned_agent: "claude".into(),
            priority: 0,
            dependencies: vec![],
            max_retries: 2,
            related_files: vec![],
            parent_id: "".into(),
            requires_approval: Some(false),
            permission_profile: "standard".into(),
        }
    }

    #[test]
    fn rejects_dependency_cycles_and_self_dependencies() {
        let db = Database::open_in_memory().unwrap();
        let a = create_task(&db, task_input("A")).unwrap();
        let b = create_task(&db, task_input("B")).unwrap();
        let c = create_task(&db, task_input("C")).unwrap();
        add_dependency(&db, &b.id, &a.id).unwrap();
        add_dependency(&db, &c.id, &b.id).unwrap();
        assert!(add_dependency(&db, &a.id, &c.id).is_err());
        assert!(add_dependency(&db, &a.id, &a.id).is_err());
        assert!(would_create_cycle(&db, &a.id, &c.id));
    }

    #[test]
    fn failed_task_blocks_dependents_and_ready_only_after_completion() {
        let db = Database::open_in_memory().unwrap();
        let a = create_task(&db, task_input("A")).unwrap();
        let b = create_task(&db, task_input("B")).unwrap();
        add_dependency(&db, &b.id, &a.id).unwrap();
        queue_task(None, &db, &a.id).unwrap();
        queue_task(None, &db, &b.id).unwrap();
        assert_eq!(get_task(&db, &a.id).unwrap().status, "ready");
        assert_eq!(get_task(&db, &b.id).unwrap().status, "blocked");
        set_task_status(None, &db, &a.id, "completed", "done").unwrap();
        assert_eq!(get_task(&db, &b.id).unwrap().status, "ready");

        let c = create_task(&db, task_input("C")).unwrap();
        let d = create_task(&db, task_input("D")).unwrap();
        add_dependency(&db, &d.id, &c.id).unwrap();
        queue_task(None, &db, &c.id).unwrap();
        queue_task(None, &db, &d.id).unwrap();
        set_task_status(None, &db, &c.id, "failed", "boom").unwrap();
        let blocked = get_task(&db, &d.id).unwrap();
        assert_eq!(blocked.status, "blocked");
        assert!(blocked.last_decision.contains("failed"));
    }

    #[test]
    fn scheduler_respects_concurrency_limits_and_never_dispatches_twice() {
        let db = Database::open_in_memory().unwrap();
        for i in 0..3 {
            let t = create_task(&db, task_input(&format!("T{i}"))).unwrap();
            queue_task(None, &db, &t.id).unwrap();
        }
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = calls.clone();
        let decisions = tick_with(None, &db, 2, |_| true, |task| {
            let n = calls_ref.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(format!("session-{n}-{}", task.id))
        });
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert!(decisions.iter().any(|d| d.decision == "deferred"));
        assert_eq!(list_tasks(&db, None).iter().filter(|t| t.status == "running").count(), 2);
        // Second tick with limit 2 must not dispatch anything new (two already running).
        let decisions2 = tick_with(None, &db, 2, |_| true, |_| Ok("dup".into()));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert!(decisions2.iter().all(|d| d.decision == "deferred"));
    }

    #[test]
    fn approval_required_tasks_wait_until_exact_approval_then_run_once() {
        let db = Database::open_in_memory().unwrap();
        let mut input = task_input("guarded");
        input.requires_approval = Some(true);
        let t = create_task(&db, input).unwrap();
        queue_task(None, &db, &t.id).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        tick_with(None, &db, 4, |_| true, |_| { c.fetch_add(1, Ordering::SeqCst); Ok("s".into()) });
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(get_task(&db, &t.id).unwrap().status, "waiting_approval");
        let pending = approvals::list_pending(&db);
        assert_eq!(pending.len(), 1);
        approvals::decide(&db, &pending[0].id, true, "user", "go").unwrap();
        let c2 = calls.clone();
        tick_with(None, &db, 4, |_| true, |_| { c2.fetch_add(1, Ordering::SeqCst); Ok("s1".into()) });
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(get_task(&db, &t.id).unwrap().status, "running");
    }

    #[test]
    fn retry_is_bounded() {
        let db = Database::open_in_memory().unwrap();
        let mut input = task_input("flaky");
        input.max_retries = 1;
        let t = create_task(&db, input).unwrap();
        queue_task(None, &db, &t.id).unwrap();
        set_task_status(None, &db, &t.id, "failed", "nope").unwrap();
        retry_task(None, &db, &t.id).unwrap();
        set_task_status(None, &db, &t.id, "failed", "nope again").unwrap();
        assert!(retry_task(None, &db, &t.id).is_err());
    }
}
