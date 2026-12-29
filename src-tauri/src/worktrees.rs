use crate::approvals::{self, ApprovalInput};
use crate::audit;
use crate::db::Database;
use crate::events;
use crate::security::{now_ms, validate_workspace};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::AppHandle;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Worktree {
    pub id: String,
    pub project_id: String,
    pub session_id: String,
    pub path: String,
    pub branch: String,
    pub base_ref: String,
    pub state: String,
    pub created: i64,
    pub updated: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorktreeStatus {
    pub worktree: Worktree,
    pub exists: bool,
    pub dirty: bool,
    pub changed_files: Vec<String>,
    pub head: String,
    pub branch: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Conflict {
    pub id: String,
    pub project_id: String,
    pub kind: String,
    pub severity: String,
    pub message: String,
    pub files: Vec<String>,
    pub sessions: Vec<String>,
    pub detected: i64,
    pub resolved: Option<i64>,
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().map_err(|e| format!("Could not run git: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(crate::security::redact_secrets(err.trim()).chars().take(500).collect());
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

pub fn worktree_base_dir() -> Result<PathBuf, String> {
    let base = std::env::var("KELMIS_DATA_DIR").or_else(|_| std::env::var("NIVORA_DATA_DIR"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::data_dir().map(|d| d.join("kelmis")))
        .unwrap_or_else(|| PathBuf::from(".kelmis"));
    let dir = base.join("worktrees");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create worktree folder: {e}"))?;
    dir.canonicalize().map_err(|e| format!("Could not resolve worktree folder: {e}"))
}

fn valid_branch(branch: &str) -> bool {
    let b = branch.trim();
    !b.is_empty()
        && b.len() <= 120
        && !b.starts_with('-')
        && !b.starts_with('/')
        && !b.ends_with('/')
        && !b.contains("..")
        && !b.contains("//")
        && !b.contains(' ')
        && b.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'))
}

fn row_to_worktree(r: &rusqlite::Row<'_>) -> rusqlite::Result<Worktree> {
    Ok(Worktree {
        id: r.get(0)?,
        project_id: r.get(1)?,
        session_id: r.get(2)?,
        path: r.get(3)?,
        branch: r.get(4)?,
        base_ref: r.get(5)?,
        state: r.get(6)?,
        created: r.get(7)?,
        updated: r.get(8)?,
    })
}

const WT_COLS: &str = "id, project_id, session_id, path, branch, base_ref, state, created, updated";

pub fn list_worktrees(db: &Database, project_id: Option<&str>) -> Vec<Worktree> {
    db.query(|conn| {
        let (sql, args): (String, Vec<String>) = match project_id.filter(|s| !s.trim().is_empty()) {
            Some(p) => (format!("SELECT {WT_COLS} FROM worktrees WHERE project_id = ? ORDER BY created DESC"), vec![p.to_string()]),
            None => (format!("SELECT {WT_COLS} FROM worktrees ORDER BY created DESC"), vec![]),
        };
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), row_to_worktree)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

pub fn get_worktree(db: &Database, id: &str) -> Option<Worktree> {
    use rusqlite::OptionalExtension;
    db.query(|conn| conn.query_row(&format!("SELECT {WT_COLS} FROM worktrees WHERE id = ?"), params![id], row_to_worktree).optional())
        .ok()
        .flatten()
}

fn dirty_files(path: &Path) -> Vec<String> {
    git(path, &["status", "--porcelain"])
        .map(|out| {
            out.lines()
                .filter(|l| l.len() > 3)
                .map(|l| l[3..].trim().trim_matches('"').to_string())
                .collect()
        })
        .unwrap_or_default()
}

pub fn inspect_worktree(db: &Database, id: &str) -> Result<WorktreeStatus, String> {
    let wt = get_worktree(db, id).ok_or_else(|| "Worktree not found.".to_string())?;
    let path = PathBuf::from(&wt.path);
    let exists = path.is_dir();
    let changed_files = if exists { dirty_files(&path) } else { vec![] };
    let head = if exists { git(&path, &["rev-parse", "HEAD"]).map(|s| s.trim().to_string()).unwrap_or_default() } else { String::new() };
    let branch = if exists {
        git(&path, &["rev-parse", "--abbrev-ref", "HEAD"]).map(|s| s.trim().to_string()).unwrap_or_default()
    } else {
        wt.branch.clone()
    };
    Ok(WorktreeStatus {
        worktree: wt,
        exists,
        dirty: !changed_files.is_empty(),
        changed_files,
        head,
        branch,
    })
}

/// Creates an isolated worktree under the app-managed folder with a fresh branch.
#[allow(clippy::too_many_arguments)]
pub fn create_worktree_in(
    app: Option<&AppHandle>,
    db: &Database,
    base_dir: &Path,
    project_id: &str,
    workspace: &Path,
    branch: &str,
    base_ref: &str,
    session_id: &str,
) -> Result<Worktree, String> {
    let root = validate_workspace(&workspace.to_string_lossy())?;
    if git(&root, &["rev-parse", "--is-inside-work-tree"]).is_err() {
        return Err("Workspace is not a git repository.".into());
    }
    let branch = branch.trim();
    if !valid_branch(branch) {
        return Err("Branch name contains characters that are not allowed.".into());
    }
    if git(&root, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_ok() {
        return Err(format!("Branch '{branch}' already exists; pick a new branch name."));
    }
    let base_dir = base_dir.canonicalize().map_err(|_| "Worktree base folder does not exist.".to_string())?;
    let id = uuid::Uuid::new_v4().to_string();
    let project_dir = base_dir.join(if project_id.trim().is_empty() { "default" } else { project_id.trim() });
    std::fs::create_dir_all(&project_dir).map_err(|e| format!("Could not create project worktree folder: {e}"))?;
    let target = project_dir.join(&id[..8]);
    if !target.starts_with(&base_dir) {
        return Err("Worktree path escapes the managed folder.".into());
    }
    let target_str = target.to_string_lossy().to_string();
    let base = if base_ref.trim().is_empty() { "HEAD" } else { base_ref.trim() };
    git(&root, &["worktree", "add", "-b", branch, &target_str, base]).map_err(|e| format!("Could not create worktree: {e}"))?;
    let now = now_ms();
    let wt = Worktree {
        id,
        project_id: project_id.trim().to_string(),
        session_id: session_id.trim().to_string(),
        path: target_str,
        branch: branch.to_string(),
        base_ref: base.to_string(),
        state: "active".into(),
        created: now,
        updated: now,
    };
    db.query(|conn| {
        conn.execute(
            "INSERT INTO worktrees(id, project_id, session_id, path, branch, base_ref, state, created, updated) VALUES(?, ?, ?, ?, ?, ?, 'active', ?, ?)",
            params![wt.id, wt.project_id, wt.session_id, wt.path, wt.branch, wt.base_ref, now, now],
        )?;
        Ok(())
    })?;
    audit::record(db, "user", "worktree.created", &wt.id, &wt.path, "ok", &wt.branch);
    events::emit(app, db, "worktree.created", &wt.project_id, &wt.session_id, json!({"worktree_id": wt.id, "path": wt.path, "branch": wt.branch}));
    Ok(wt)
}

pub fn create_worktree(app: Option<&AppHandle>, db: &Database, project_id: &str, workspace: &Path, branch: &str, base_ref: &str, session_id: &str) -> Result<Worktree, String> {
    let base = worktree_base_dir()?;
    create_worktree_in(app, db, &base, project_id, workspace, branch, base_ref, session_id)
}

pub fn assign_worktree(db: &Database, worktree_id: &str, session_id: &str) -> Result<Worktree, String> {
    let mut wt = get_worktree(db, worktree_id).ok_or_else(|| "Worktree not found.".to_string())?;
    db.query(|conn| {
        conn.execute("UPDATE worktrees SET session_id = ?, updated = ? WHERE id = ?", params![session_id.trim(), now_ms(), worktree_id])?;
        Ok(())
    })?;
    wt.session_id = session_id.trim().to_string();
    Ok(wt)
}

/// Removes a worktree. Dirty worktrees require an approved, exact `worktree.remove` action.
pub fn remove_worktree(app: Option<&AppHandle>, db: &Database, id: &str, base_dir: &Path, workspace: &Path) -> Result<(), String> {
    let status = inspect_worktree(db, id)?;
    let wt = status.worktree.clone();
    let path = PathBuf::from(&wt.path);
    let root = base_dir.canonicalize().map_err(|_| "Worktree base folder does not exist.".to_string())?;
    if path.exists() {
        let canon = path.canonicalize().map_err(|e| format!("Could not resolve worktree path: {e}"))?;
        if !canon.starts_with(&root) {
            return Err("Refusing to remove a path outside the managed worktree folder.".into());
        }
    }
    let ws = validate_workspace(&workspace.to_string_lossy())?;
    if status.dirty {
        let input = ApprovalInput {
            session_id: wt.session_id.clone(),
            project_id: wt.project_id.clone(),
            action: "worktree.remove".into(),
            executable: "git".into(),
            args: vec!["worktree".into(), "remove".into(), "--force".into(), wt.path.clone()],
            cwd: ws.to_string_lossy().to_string(),
            target_paths: status.changed_files.clone(),
            permissions: vec!["worktree.remove_dirty".into()],
            params: json!({"worktree_id": wt.id, "path": wt.path, "files": status.changed_files}),
            explanation: format!("Discard uncommitted changes in worktree {}", wt.branch),
            ttl_ms: None,
        };
        if !approvals::has_approved_action(db, &input) {
            approvals::create(db, input)?;
            return Err("Worktree has uncommitted changes. An approval request was created; approve it, then remove again.".into());
        }
        approvals::verify_and_consume(db, &input)?;
    }
    if path.exists() {
        let target = wt.path.as_str();
        let mut args = vec!["worktree", "remove"];
        if status.dirty {
            args.push("--force");
        }
        args.push(target);
        git(&ws, &args).map_err(|e| format!("Could not remove worktree: {e}"))?;
    }
    db.query(|conn| {
        conn.execute("UPDATE worktrees SET state = 'removed', updated = ? WHERE id = ?", params![now_ms(), id])?;
        Ok(())
    })?;
    audit::record(db, "user", "worktree.removed", id, &wt.path, "ok", &wt.branch);
    events::emit(app, db, "worktree.removed", &wt.project_id, &wt.session_id, json!({"worktree_id": id, "path": wt.path}));
    Ok(())
}

fn upsert_conflict(db: &Database, project_id: &str, kind: &str, severity: &str, message: &str, files: &[String], sessions: &[String]) {
    let existing: Option<String> = db
        .query(|conn| {
            use rusqlite::OptionalExtension;
            conn.query_row(
                "SELECT id FROM conflicts WHERE project_id = ? AND kind = ? AND message = ? AND resolved IS NULL",
                params![project_id, kind, message],
                |r| r.get(0),
            )
            .optional()
        })
        .ok()
        .flatten();
    if existing.is_some() {
        return;
    }
    let id = uuid::Uuid::new_v4().to_string();
    let _ = db.query(|conn| {
        conn.execute(
            "INSERT INTO conflicts(id, project_id, kind, severity, message, files_json, sessions_json, detected) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                id,
                project_id,
                kind,
                severity,
                message,
                serde_json::to_string(files).unwrap_or_else(|_| "[]".into()),
                serde_json::to_string(sessions).unwrap_or_else(|_| "[]".into()),
                now_ms()
            ],
        )?;
        Ok(())
    });
}

/// Advisory conflict scan: overlapping worktree edits, multiple agents in one shared dir, dirty main tree, branch clashes.
pub fn detect_conflicts(app: Option<&AppHandle>, db: &Database, project_id: &str, workspace: &Path) -> Result<Vec<Conflict>, String> {
    let ws = validate_workspace(&workspace.to_string_lossy())?;
    let worktrees = list_worktrees(db, Some(project_id));
    let mut file_owners: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    let mut branch_heads: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    for wt in &worktrees {
        if wt.state != "active" {
            continue;
        }
        if let Ok(status) = inspect_worktree(db, &wt.id) {
            if status.exists {
                for f in &status.changed_files {
                    file_owners.entry(f.clone()).or_default().push(wt.branch.clone());
                }
                branch_heads.entry(status.branch.clone()).or_default().push(wt.id.clone());
            }
        }
    }
    for (file, branches) in &file_owners {
        if branches.len() > 1 {
            upsert_conflict(
                db,
                project_id,
                "overlapping_files",
                "warning",
                &format!("Multiple worktrees modified {file}"),
                std::slice::from_ref(file),
                branches,
            );
        }
    }
    for (branch, ids) in &branch_heads {
        if ids.len() > 1 {
            upsert_conflict(db, project_id, "branch_conflict", "error", &format!("Several worktrees point at branch {branch}"), &[], ids);
        }
    }
    let main_branch = git(&ws, &["rev-parse", "--abbrev-ref", "HEAD"]).map(|s| s.trim().to_string()).unwrap_or_default();
    for wt in &worktrees {
        if wt.state == "active" && wt.branch == main_branch {
            upsert_conflict(
                db,
                project_id,
                "branch_conflict",
                "error",
                &format!("Worktree branch {} is the same branch checked out in the main workspace", wt.branch),
                &[],
                std::slice::from_ref(&wt.id),
            );
        }
    }
    let main_dirty = dirty_files(&ws);
    if !main_dirty.is_empty() {
        let shared_sessions: Vec<String> = db
            .query(|conn| {
                let mut stmt = conn.prepare(
                    "SELECT id FROM agent_sessions WHERE project_id = ? AND state IN ('starting', 'running') AND (working_dir = ? OR worktree_id = '')",
                )?;
                let rows = stmt.query_map(params![project_id, ws.to_string_lossy()], |r| r.get::<_, String>(0))?;
                Ok(rows.filter_map(|r| r.ok()).collect())
            })
            .unwrap_or_default();
        if !shared_sessions.is_empty() {
            upsert_conflict(
                db,
                project_id,
                "uncommitted_changes",
                "warning",
                "Agents are working in a main workspace that has uncommitted changes",
                &main_dirty,
                &shared_sessions,
            );
        }
    }
    let shared: Vec<(String, String)> = db
        .query(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, working_dir FROM agent_sessions WHERE project_id = ? AND state IN ('starting', 'running') AND worktree_id = ''",
            )?;
            let rows = stmt.query_map(params![project_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            Ok(rows.filter_map(|r| r.ok()).collect())
        })
        .unwrap_or_default();
    let mut by_dir: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    for (id, dir) in shared {
        by_dir.entry(dir).or_default().push(id);
    }
    for (dir, sessions) in by_dir {
        if sessions.len() > 1 {
            upsert_conflict(
                db,
                project_id,
                "shared_workspace",
                "warning",
                &format!("Multiple agents share the workspace {dir} (advisory only — no filesystem isolation)"),
                &[],
                &sessions,
            );
        }
    }
    let conflicts = list_conflicts(db, project_id);
    for c in &conflicts {
        if c.resolved.is_none() && c.detected >= now_ms() - 1000 {
            events::emit(app, db, "conflict.detected", project_id, "", json!({"conflict_id": c.id, "kind": c.kind, "severity": c.severity, "message": c.message}));
        }
    }
    Ok(conflicts)
}

pub fn list_conflicts(db: &Database, project_id: &str) -> Vec<Conflict> {
    db.query(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, project_id, kind, severity, message, files_json, sessions_json, detected, resolved FROM conflicts WHERE project_id = ? AND resolved IS NULL ORDER BY detected DESC",
        )?;
        let rows = stmt.query_map(params![project_id], |r| {
            let files: String = r.get(5)?;
            let sessions: String = r.get(6)?;
            Ok(Conflict {
                id: r.get(0)?,
                project_id: r.get(1)?,
                kind: r.get(2)?,
                severity: r.get(3)?,
                message: r.get(4)?,
                files: serde_json::from_str(&files).unwrap_or_default(),
                sessions: serde_json::from_str(&sessions).unwrap_or_default(),
                detected: r.get(7)?,
                resolved: r.get(8)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

pub fn resolve_conflict(db: &Database, id: &str) -> Result<(), String> {
    let changed = db
        .query(|conn| conn.execute("UPDATE conflicts SET resolved = ? WHERE id = ? AND resolved IS NULL", params![now_ms(), id]))
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("Conflict not found or already resolved.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git_repo() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nivora-wt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q"]).unwrap();
        git(&dir, &["config", "user.email", "test@example.com"]).unwrap();
        git(&dir, &["config", "user.name", "Test"]).unwrap();
        std::fs::write(dir.join("README.md"), "hello\n").unwrap();
        git(&dir, &["add", "."]).unwrap();
        git(&dir, &["commit", "-q", "-m", "init"]).unwrap();
        dir
    }

    #[test]
    fn worktree_create_conflict_dirty_protection_and_safe_removal() {
        let repo = git_repo();
        let base = std::env::temp_dir().join(format!("nivora-wtbase-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();
        let db = Database::open_in_memory().unwrap();
        let wt = create_worktree_in(None, &db, &base, "p1", &repo, "agent/one", "", "s1").unwrap();
        assert!(Path::new(&wt.path).is_dir());
        assert!(create_worktree_in(None, &db, &base, "p1", &repo, "agent/one", "", "s1").is_err(), "duplicate branch rejected");
        assert!(create_worktree_in(None, &db, &base, "p1", &repo, "../escape", "", "s1").is_err());
        assert_eq!(list_worktrees(&db, Some("p1")).len(), 1);

        // Make it dirty and try to remove without approval.
        std::fs::write(Path::new(&wt.path).join("dirty.txt"), "work in progress").unwrap();
        let status = inspect_worktree(&db, &wt.id).unwrap();
        assert!(status.dirty);
        let err = remove_worktree(None, &db, &wt.id, &base, &repo).unwrap_err();
        assert!(err.contains("uncommitted changes"));
        assert!(Path::new(&wt.path).is_dir(), "dirty worktree must survive");
        let pending = approvals::list_pending(&db);
        assert_eq!(pending.len(), 1);
        approvals::decide(&db, &pending[0].id, true, "user", "discard").unwrap();
        remove_worktree(None, &db, &wt.id, &base, &repo).unwrap();
        assert!(!Path::new(&wt.path).exists());
        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn detects_overlapping_worktree_edits() {
        let repo = git_repo();
        let base = std::env::temp_dir().join(format!("nivora-wtbase-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();
        let db = Database::open_in_memory().unwrap();
        let a = create_worktree_in(None, &db, &base, "p1", &repo, "agent/a", "", "").unwrap();
        let b = create_worktree_in(None, &db, &base, "p1", &repo, "agent/b", "", "").unwrap();
        std::fs::write(Path::new(&a.path).join("shared.txt"), "a").unwrap();
        std::fs::write(Path::new(&b.path).join("shared.txt"), "b").unwrap();
        let conflicts = detect_conflicts(None, &db, "p1", &repo).unwrap();
        assert!(conflicts.iter().any(|c| c.kind == "overlapping_files" && c.files.contains(&"shared.txt".to_string())));
        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&repo);
    }
}
