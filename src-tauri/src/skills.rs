//! Skills & recipes: reusable prompt skills and multi-step workflow recipes.
//! A skill runs as an agent session; a recipe is expanded into a task graph.
use crate::agents::AgentHarness;
use crate::db::Database;
use crate::security::now_ms;
use crate::sessions::{self, AgentSession, SessionManager, SessionRequest};
use crate::tasks::{self, Task};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tauri::AppHandle;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Skill {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub description: String,
    pub publisher: String,
    pub version: String,
    pub source: String,
    pub manifest: Value,
    pub enabled: bool,
    pub installed: bool,
    pub integrity: String,
    pub project_id: String,
    pub runtime_compat: Vec<String>,
    pub required_tools: Vec<String>,
    pub required_permissions: Vec<String>,
    pub created: i64,
    pub updated: i64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct SkillInput {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default = "default_kind")]
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub manifest: Value,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub runtime_compat: Vec<String>,
    #[serde(default)]
    pub required_tools: Vec<String>,
    #[serde(default)]
    pub required_permissions: Vec<String>,
}

fn default_kind() -> String {
    "skill".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SkillExecution {
    pub id: String,
    pub skill_id: String,
    pub project_id: String,
    pub session_id: String,
    pub status: String,
    pub started: i64,
    pub ended: Option<i64>,
    pub result: Value,
}

const SKILL_COLS: &str = "id, kind, name, description, publisher, version, source, manifest_json, enabled, installed, integrity, project_id, runtime_compat_json, required_tools_json, required_permissions_json, created, updated";

fn split_list(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
}

fn integrity_of(manifest: &Value) -> String {
    let mut hasher = Sha256::new();
    hasher.update(manifest.to_string().as_bytes());
    format!("sha256:{:x}", hasher.finalize())
}

fn row_to_skill(r: &rusqlite::Row<'_>) -> rusqlite::Result<Skill> {
    let manifest_raw: String = r.get(7)?;
    Ok(Skill {
        id: r.get(0)?,
        kind: r.get(1)?,
        name: r.get(2)?,
        description: r.get(3)?,
        publisher: r.get(4)?,
        version: r.get(5)?,
        source: r.get(6)?,
        manifest: serde_json::from_str(&manifest_raw).unwrap_or(Value::Null),
        enabled: r.get::<_, i64>(8)? != 0,
        installed: r.get::<_, i64>(9)? != 0,
        integrity: r.get(10)?,
        project_id: r.get(11)?,
        runtime_compat: split_list(&r.get::<_, String>(12)?),
        required_tools: split_list(&r.get::<_, String>(13)?),
        required_permissions: split_list(&r.get::<_, String>(14)?),
        created: r.get(15)?,
        updated: r.get(16)?,
    })
}

fn row_to_execution(r: &rusqlite::Row<'_>) -> rusqlite::Result<SkillExecution> {
    let raw: String = r.get(7)?;
    Ok(SkillExecution {
        id: r.get(0)?,
        skill_id: r.get(1)?,
        project_id: r.get(2)?,
        session_id: r.get(3)?,
        status: r.get(4)?,
        started: r.get(5)?,
        ended: r.get(6)?,
        result: serde_json::from_str(&raw).unwrap_or(Value::Null),
    })
}

#[allow(clippy::too_many_arguments)]
fn curated(
    id: &str,
    kind: &str,
    name: &str,
    description: &str,
    publisher: &str,
    version: &str,
    manifest: Value,
    runtime_compat: &[&str],
    required_tools: &[&str],
) -> Skill {
    let now = 0;
    Skill {
        id: id.into(),
        kind: kind.into(),
        name: name.into(),
        description: description.into(),
        publisher: publisher.into(),
        version: version.into(),
        source: "builtin".into(),
        integrity: integrity_of(&manifest),
        manifest,
        enabled: true,
        installed: false,
        project_id: String::new(),
        runtime_compat: runtime_compat.iter().map(|s| s.to_string()).collect(),
        required_tools: required_tools.iter().map(|s| s.to_string()).collect(),
        required_permissions: vec!["filesystem".into()],
        created: now,
        updated: now,
    }
}

/// Built-in catalog. Everything here is plain prompt/workflow data — no bundled code to trust blindly.
pub fn curated_skills() -> Vec<Skill> {
    let s = |id: &str, name: &str, description: &str, manifest: Value, tools: &[&str]| {
        curated(id, "skill", name, description, "Kelmis", "1.0.0", manifest, &["opencode", "claude", "codex"], tools)
    };
    vec![
        s(
            "code-review",
            "Code Review",
            "Review the current diff for bugs, security issues and regressions.",
            json!({"prompt": "Act as a senior code reviewer. Review the current uncommitted changes in this workspace. Group findings by severity (critical, warning, suggestion), cite file paths and line numbers, and do not edit files unless asked."}),
            &[],
        ),
        s(
            "test-writer",
            "Test Writer",
            "Write focused tests for the selected code and run them.",
            json!({"prompt": "Write focused, high-value tests for the feature or files the user describes. Match the project's existing test framework and conventions. Run the tests and fix only failures in your new tests."}),
            &[],
        ),
        s(
            "refactor",
            "Safe Refactor",
            "Refactor code without changing behaviour, keeping the diff minimal.",
            json!({"prompt": "Refactor the described code for clarity and maintainability without changing behaviour. Keep the diff small and explain each change. Run the existing tests afterwards if available."}),
            &[],
        ),
        s(
            "bug-hunt",
            "Bug Hunt",
            "Reproduce, locate and fix a bug with a regression test.",
            json!({"prompt": "Reproduce the reported bug, find its root cause, implement the smallest correct fix, and add a regression test. Report what you changed and how you verified it."}),
            &[],
        ),
        s(
            "explain-codebase",
            "Explain Codebase",
            "Give a guided tour of the repository architecture.",
            json!({"prompt": "Explore this repository and explain its architecture: entry points, main modules, data flow and where the important decisions live. Be concise and point to real files."}),
            &[],
        ),
        curated(
            "ship-feature",
            "recipe",
            "Ship a Feature",
            "Break a feature request into plan, implement, test and review steps.",
            "Kelmis",
            "1.0.0",
            json!({"steps": [
                {"title": "Plan the feature", "prompt": "Break the feature request into concrete file-level steps. Do not edit files yet."},
                {"title": "Implement the feature", "prompt": "Implement the planned feature with minimal, well-structured changes."},
                {"title": "Add tests and verify", "prompt": "Add tests for the new feature and run the project's build/test commands."},
                {"title": "Review the changes", "prompt": "Review the full diff for bugs, edge cases and regressions. Fix anything you find."}
            ]}),
            &["opencode", "claude", "codex"],
            &["filesystem"],
        ),
        curated(
            "fix-failing-tests",
            "recipe",
            "Fix Failing Tests",
            "Diagnose failures, fix them, then verify the suite passes.",
            "Kelmis",
            "1.0.0",
            json!({"steps": [
                {"title": "Reproduce failures", "prompt": "Run the test suite, capture the failures and identify the likely root causes."},
                {"title": "Fix the failures", "prompt": "Fix the root causes of the failing tests without weakening assertions."},
                {"title": "Verify the suite", "prompt": "Run the full test suite again and report the result."}
            ]}),
            &["opencode", "claude", "codex"],
            &["filesystem"],
        ),
    ]
}

pub fn list_skills(db: &Database, project_id: Option<&str>) -> Vec<Skill> {
    let rows = db
        .query(|conn| {
            let (sql, args): (String, Vec<String>) = match project_id.filter(|s| !s.trim().is_empty()) {
                Some(p) => (
                    format!("SELECT {SKILL_COLS} FROM skills WHERE project_id = ? OR project_id = '' ORDER BY kind, name COLLATE NOCASE"),
                    vec![p.to_string()],
                ),
                None => (format!("SELECT {SKILL_COLS} FROM skills ORDER BY kind, name COLLATE NOCASE"), vec![]),
            };
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), row_to_skill)?;
            Ok(rows.filter_map(|r| r.ok()).collect::<Vec<_>>())
        })
        .unwrap_or_default();
    rows
}

pub fn get_skill(db: &Database, id: &str) -> Option<Skill> {
    db.query(|conn| {
        conn.query_row(&format!("SELECT {SKILL_COLS} FROM skills WHERE id = ?"), params![id], row_to_skill).optional()
    })
    .ok()
    .flatten()
}

/// Returns the catalog, marking entries that are already installed in the database.
pub fn list_catalog(db: &Database) -> Vec<Skill> {
    let installed: HashMap<String, Skill> = list_skills(db, None).into_iter().map(|s| (s.id.clone(), s)).collect();
    curated_skills()
        .into_iter()
        .map(|mut c| {
            if let Some(saved) = installed.get(&c.id) {
                c.installed = true;
                c.enabled = saved.enabled;
                c.integrity = saved.integrity.clone();
            }
            c
        })
        .collect()
}

fn validate_input(input: &SkillInput) -> Result<(), String> {
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err("Skill name must be between 1 and 80 characters.".into());
    }
    if !matches!(input.kind.as_str(), "skill" | "recipe") {
        return Err("Skill kind must be 'skill' or 'recipe'.".into());
    }
    if !input.manifest.is_object() {
        return Err("Skill manifest must be a JSON object.".into());
    }
    if input.kind == "recipe" {
        let steps = input.manifest.get("steps").and_then(|s| s.as_array());
        if steps.map(|s| s.is_empty()).unwrap_or(true) {
            return Err("A recipe needs at least one step in manifest.steps.".into());
        }
    } else if input.manifest.get("prompt").and_then(|p| p.as_str()).map(|p| p.trim().is_empty()).unwrap_or(true) {
        return Err("A skill needs a non-empty manifest.prompt.".into());
    }
    Ok(())
}

/// Creates or updates a skill/recipe. Built-in ids cannot be overwritten by custom ones unless updating them in place.
pub fn save_skill(db: &Database, input: SkillInput) -> Result<Skill, String> {
    validate_input(&input)?;
    let now = now_ms();
    let id = input
        .id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("skill-{}", uuid::Uuid::new_v4()));
    let existing = get_skill(db, &id);
    let source = existing.as_ref().map(|s| s.source.clone()).unwrap_or_else(|| "local".into());
    let created = existing.as_ref().map(|s| s.created).unwrap_or(now);
    let enabled = input.enabled.unwrap_or_else(|| existing.as_ref().map(|s| s.enabled).unwrap_or(true));
    let integrity = integrity_of(&input.manifest);
    db.query(|conn| {
        conn.execute(
            "INSERT INTO skills(id, kind, name, description, publisher, version, source, manifest_json, enabled, installed, integrity, project_id, runtime_compat_json, required_tools_json, required_permissions_json, created, updated)
             VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, 1, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET kind=excluded.kind, name=excluded.name, description=excluded.description, publisher=excluded.publisher, version=excluded.version, manifest_json=excluded.manifest_json, enabled=excluded.enabled, integrity=excluded.integrity, project_id=excluded.project_id, runtime_compat_json=excluded.runtime_compat_json, required_tools_json=excluded.required_tools_json, required_permissions_json=excluded.required_permissions_json, updated=excluded.updated",
            params![
                id,
                input.kind,
                input.name.trim(),
                input.description.trim(),
                if input.publisher.trim().is_empty() { "local" } else { input.publisher.trim() },
                if input.version.trim().is_empty() { "0.1.0" } else { input.version.trim() },
                source,
                input.manifest.to_string(),
                if enabled { 1 } else { 0 },
                integrity,
                input.project_id.trim(),
                json!(input.runtime_compat).to_string(),
                json!(input.required_tools).to_string(),
                json!(input.required_permissions).to_string(),
                created,
                now,
            ],
        )?;
        Ok(())
    })?;
    get_skill(db, &id).ok_or_else(|| "Skill was not saved.".into())
}

/// Installs (or refreshes) a catalog entry. Returns the stored skill.
pub fn install_curated(db: &Database, catalog_id: &str) -> Result<Skill, String> {
    let entry = curated_skills().into_iter().find(|s| s.id == catalog_id).ok_or_else(|| "Skill not found in catalog.".to_string())?;
    save_skill(
        db,
        SkillInput {
            id: Some(entry.id),
            kind: entry.kind,
            name: entry.name,
            description: entry.description,
            publisher: entry.publisher,
            version: entry.version,
            manifest: entry.manifest,
            enabled: Some(true),
            project_id: String::new(),
            runtime_compat: entry.runtime_compat,
            required_tools: entry.required_tools,
            required_permissions: entry.required_permissions,
        },
    )
}

pub fn set_enabled(db: &Database, id: &str, enabled: bool) -> Result<Skill, String> {
    let changed = db.query(|conn| {
        conn.execute("UPDATE skills SET enabled = ?, updated = ? WHERE id = ?", params![if enabled { 1 } else { 0 }, now_ms(), id])
    })?;
    if changed == 0 {
        return Err("Skill not found.".into());
    }
    get_skill(db, id).ok_or_else(|| "Skill not found.".into())
}

pub fn delete_skill(db: &Database, id: &str) -> Result<(), String> {
    let changed = db.query(|conn| {
        conn.execute("DELETE FROM skills WHERE id = ?", params![id])
    })?;
    if changed == 0 {
        return Err("Skill not found.".into());
    }
    Ok(())
}

pub fn list_executions(db: &Database, skill_id: Option<&str>, limit: i64) -> Vec<SkillExecution> {
    db.query(|conn| {
        let (sql, args): (String, Vec<String>) = match skill_id.filter(|s| !s.trim().is_empty()) {
            Some(id) => (
                "SELECT id, skill_id, project_id, session_id, status, started, ended, result_json FROM skill_executions WHERE skill_id = ? ORDER BY started DESC LIMIT ?".into(),
                vec![id.to_string(), limit.clamp(1, 500).to_string()],
            ),
            None => (
                "SELECT id, skill_id, project_id, session_id, status, started, ended, result_json FROM skill_executions ORDER BY started DESC LIMIT ?".into(),
                vec![limit.clamp(1, 500).to_string()],
            ),
        };
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), row_to_execution)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

fn record_execution(db: &Database, skill_id: &str, project_id: &str, session_id: &str, status: &str, result: Value) -> SkillExecution {
    let id = uuid::Uuid::new_v4().to_string();
    let now = now_ms();
    let ended = if status == "running" { None } else { Some(now) };
    let _ = db.query(|conn| {
        conn.execute(
            "INSERT INTO skill_executions(id, skill_id, project_id, session_id, status, started, ended, result_json) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
            params![id, skill_id, project_id, session_id, status, now, ended, result.to_string()],
        )?;
        Ok(())
    });
    SkillExecution {
        id,
        skill_id: skill_id.to_string(),
        project_id: project_id.to_string(),
        session_id: session_id.to_string(),
        status: status.to_string(),
        started: now,
        ended,
        result,
    }
}

fn validate_runtime(skill: &Skill, runtime: &str) -> Result<(), String> {
    if skill.runtime_compat.is_empty() {
        return Ok(());
    }
    if skill.runtime_compat.iter().any(|r| r == runtime) {
        return Ok(());
    }
    Err(format!(
        "{} is not compatible with {} (supports: {}).",
        skill.name,
        runtime,
        skill.runtime_compat.join(", ")
    ))
}

/// Executes a skill as an agent session, or a recipe as a task DAG. Every execution is recorded.
#[allow(clippy::too_many_arguments)]
pub fn execute_skill(
    app: Option<AppHandle>,
    db: Arc<Database>,
    sessions: Arc<SessionManager>,
    overrides: &HashMap<String, String>,
    skill_id: &str,
    project_id: &str,
    workspace: &Path,
    runtime: &str,
    model: &str,
    input: &str,
) -> Result<SkillExecution, String> {
    let skill = get_skill(db.as_ref(), skill_id).ok_or_else(|| "Skill not found.".to_string())?;
    if !skill.enabled {
        return Err(format!("{} is disabled.", skill.name));
    }
    if skill.manifest.get("approval_required").and_then(|v| v.as_bool()).unwrap_or(false) {
        return Err("This skill requires explicit approval before running.".into());
    }
    let runtime = if runtime.trim().is_empty() { "opencode" } else { runtime.trim() };
    let parsed_runtime = AgentHarness::from_id(runtime).ok_or_else(|| "Unknown agent runtime.".to_string())?;
    validate_runtime(&skill, parsed_runtime.id())?;

    if skill.kind == "recipe" {
        let steps = skill.manifest.get("steps").and_then(|s| s.as_array()).cloned().unwrap_or_default();
        if steps.is_empty() {
            return Err("This recipe has no steps.".into());
        }
        let mut created: Vec<Task> = Vec::new();
        let mut previous: Option<String> = None;
        for (idx, step) in steps.iter().enumerate() {
            let title = step.get("title").and_then(|t| t.as_str()).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).unwrap_or_else(|| format!("Step {}", idx + 1));
            let mut prompt = step.get("prompt").and_then(|p| p.as_str()).unwrap_or("").trim().to_string();
            if !input.trim().is_empty() {
                prompt = format!("{prompt}\n\nUser request: {}", input.trim());
            }
            let step_runtime = step.get("runtime").and_then(|r| r.as_str()).unwrap_or(runtime);
            validate_runtime(&skill, step_runtime)?;
            let mut task = tasks::create_task(
                db.as_ref(),
                tasks::TaskInput {
                    project_id: project_id.to_string(),
                    title,
                    description: prompt,
                    assigned_agent: step_runtime.to_string(),
                    priority: (steps.len() - idx) as i64,
                    dependencies: vec![],
                    max_retries: 2,
                    related_files: vec![],
                    parent_id: String::new(),
                    requires_approval: Some(true),
                    permission_profile: skill_id.to_string(),
                },
            )?;
            if let Some(prev) = &previous {
                task = tasks::add_dependency(db.as_ref(), &task.id, prev)?;
            }
            previous = Some(task.id.clone());
            created.push(task);
        }
        if let Some(first) = created.first() {
            let _ = tasks::queue_task(app.as_ref(), db.as_ref(), &first.id);
        }
        let ids: Vec<String> = created.iter().map(|t| t.id.clone()).collect();
        let result = json!({"recipe": true, "task_ids": ids, "steps": created.len()});
        return Ok(record_execution(db.as_ref(), skill_id, project_id, "", "running", result));
    }

    let prompt_body = skill.manifest.get("prompt").and_then(|p| p.as_str()).unwrap_or("");
    let prompt = if input.trim().is_empty() {
        prompt_body.to_string()
    } else {
        format!("{prompt_body}\n\nUser input:\n{}", input.trim())
    };
    let request = SessionRequest {
        project_id: project_id.to_string(),
        workspace: workspace.to_string_lossy().to_string(),
        runtime: parsed_runtime.id().to_string(),
        model: model.trim().to_string(),
        prompt,
        permission_profile: "standard".into(),
        mcp_access: "inherit".into(),
        worktree_id: String::new(),
        branch: String::new(),
        metadata: json!({"skill_id": skill_id, "skill_execution": true}),
    };
    let started = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        sessions::start_session(app, db.clone(), sessions, overrides, request)
    }));
    let session: AgentSession = match started {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => {
            let _ = record_execution(db.as_ref(), skill_id, project_id, "", "failed", json!({"error": e}));
            return Err(e);
        }
        Err(_) => {
            let _ = record_execution(db.as_ref(), skill_id, project_id, "", "failed", json!({"error": "skill panicked"}));
            return Err("Skill failed to start.".into());
        }
    };
    Ok(record_execution(db.as_ref(), skill_id, project_id, &session.id, "running", json!({"session_id": session.id, "runtime": parsed_runtime.id()})))
}

/// Reconciles skill execution records against the session state they were tied to.
pub fn sync_execution_status(db: &Database, session_id: &str, state: &str) -> usize {
    let status = match state {
        "completed" => "completed",
        "failed" => "failed",
        "stopped" => "stopped",
        _ => return 0,
    };
    db.query(|conn| {
        conn.execute(
            "UPDATE skill_executions SET status = ?, ended = ? WHERE session_id = ? AND status = 'running'",
            params![status, now_ms(), session_id],
        )
    })
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curated_recipes_accept_agent_runtimes() {
        let recipes: Vec<Skill> = curated_skills().into_iter().filter(|s| s.kind == "recipe").collect();
        assert!(!recipes.is_empty());
        for recipe in recipes {
            for runtime in ["opencode", "claude", "codex"] {
                assert!(validate_runtime(&recipe, runtime).is_ok(), "{} should accept {}", recipe.id, runtime);
            }
        }
    }

    #[test]
    fn catalog_installs_saves_and_validates() {
        let db = Database::open_in_memory().unwrap();
        let catalog = list_catalog(&db);
        assert!(catalog.len() >= 4);
        assert!(catalog.iter().all(|s| !s.installed));
        let installed = install_curated(&db, "code-review").unwrap();
        assert!(installed.installed);
        assert!(installed.integrity.starts_with("sha256:"));
        let catalog = list_catalog(&db);
        assert!(catalog.iter().find(|s| s.id == "code-review").unwrap().installed);

        let bad = save_skill(&db, SkillInput { id: None, kind: "recipe".into(), name: "Bad".into(), description: String::new(), publisher: String::new(), version: String::new(), manifest: json!({}), enabled: None, project_id: String::new(), runtime_compat: vec![], required_tools: vec![], required_permissions: vec![] });
        assert!(bad.is_err());
        let good = save_skill(&db, SkillInput { id: None, kind: "skill".into(), name: "Mine".into(), description: "d".into(), publisher: String::new(), version: "1.0.0".into(), manifest: json!({"prompt": "do the thing"}), enabled: None, project_id: String::new(), runtime_compat: vec!["claude".into()], required_tools: vec![], required_permissions: vec![] }).unwrap();
        assert!(good.id.starts_with("skill-"));
        assert!(delete_skill(&db, &good.id).is_ok());
    }
}
