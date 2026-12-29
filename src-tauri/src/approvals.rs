use crate::audit;
use crate::db::Database;
use crate::security::now_ms;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub const DEFAULT_TTL_MS: i64 = 15 * 60 * 1000;
pub const PERMISSION_SCOPES: &[&str] = &[
    "application",
    "workspace",
    "project",
    "runtime",
    "agent_session",
    "mcp_server",
    "mcp_tool",
    "filesystem_path",
];

/// Approval engine handles the approval queue, single-use consumption, and permission scoping.
#[derive(Clone)]
pub struct ApprovalEngine {
    db: Arc<Database>,
}

impl ApprovalEngine {
    pub fn new(db: &Arc<Database>) -> Result<Self, String> {
        Ok(Self { db: db.clone() })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApprovalInput {
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub project_id: String,
    pub action: String,
    #[serde(default)]
    pub executable: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub target_paths: Vec<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub params: Value,
    #[serde(default)]
    pub explanation: String,
    pub ttl_ms: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Approval {
    pub id: String,
    pub session_id: String,
    pub project_id: String,
    pub action: String,
    pub executable: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub target_paths: Vec<String>,
    pub permissions: Vec<String>,
    pub params: Value,
    pub explanation: String,
    pub action_hash: String,
    pub status: String,
    pub created: i64,
    pub expires: i64,
    pub decided_at: Option<i64>,
    pub decided_by: String,
    pub decision_note: String,
    pub used_at: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PermissionGrant {
    pub scope: String,
    pub scope_id: String,
    pub permission: String,
    pub granted: bool,
}

/// Stable hash of the exact reviewed operation. Changing any argument, cwd, target or param changes the hash.
pub fn action_hash(input: &ApprovalInput) -> String {
    let canonical = json!({
        "action": input.action.trim(),
        "executable": input.executable.trim(),
        "args": input.args,
        "cwd": input.cwd.trim(),
        "target_paths": input.target_paths,
        "permissions": input.permissions,
        "params": input.params,
    });
    let mut hasher = Sha256::new();
    hasher.update(canonical.to_string().as_bytes());
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn parse_json<T: serde::de::DeserializeOwned>(raw: &str, fallback: T) -> T {
    serde_json::from_str(raw).unwrap_or(fallback)
}

fn row_to_approval(r: &rusqlite::Row<'_>) -> rusqlite::Result<Approval> {
    let args_json: String = r.get(6)?;
    let targets_json: String = r.get(7)?;
    let perms_json: String = r.get(8)?;
    let params_json: String = r.get(9)?;
    Ok(Approval {
        id: r.get(0)?,
        session_id: r.get(1)?,
        project_id: r.get(2)?,
        action: r.get(3)?,
        executable: r.get(4)?,
        cwd: r.get(5)?,
        args: parse_json(&args_json, Vec::new()),
        target_paths: parse_json(&targets_json, Vec::new()),
        permissions: parse_json(&perms_json, Vec::new()),
        params: parse_json(&params_json, Value::Null),
        explanation: r.get(10)?,
        action_hash: r.get(11)?,
        status: r.get(12)?,
        created: r.get(13)?,
        expires: r.get(14)?,
        decided_at: r.get(15)?,
        decided_by: r.get(16)?,
        decision_note: r.get(17)?,
        used_at: r.get(18)?,
    })
}

const APPROVAL_COLS: &str = "id, session_id, project_id, action, executable, cwd, args_json, target_paths_json, permissions_json, params_json, explanation, action_hash, status, created, expires, decided_at, decided_by, decision_note, used_at";

/// Moves expired pending requests to `expired`. Cheap, called before every read.
pub fn expire_stale(db: &Database) -> usize {
    let now = now_ms();
    db.query(|conn| {
        Ok(conn.execute(
            "UPDATE approvals SET status = 'expired', decided_at = ?, decided_by = 'system' WHERE status = 'pending' AND expires <= ?",
            params![now, now],
        )?)
    })
    .unwrap_or(0)
}

pub fn create(db: &Database, input: ApprovalInput) -> Result<Approval, String> {
    let action = input.action.trim().to_string();
    if action.is_empty() {
        return Err("Approval requests need an action.".into());
    }
    if input.executable.trim().is_empty() && input.action == "execute" {
        return Err("Executable approvals need the exact executable path.".into());
    }
    let hash = action_hash(&input);
    let id = uuid::Uuid::new_v4().to_string();
    let now = now_ms();
    let ttl = input.ttl_ms.unwrap_or(DEFAULT_TTL_MS).clamp(1000, 24 * 60 * 60 * 1000);
    let expires = now + ttl;
    let args_json = serde_json::to_string(&input.args).unwrap_or_else(|_| "[]".into());
    let targets_json = serde_json::to_string(&input.target_paths).unwrap_or_else(|_| "[]".into());
    let perms_json = serde_json::to_string(&input.permissions).unwrap_or_else(|_| "[]".into());
    let params_json = serde_json::to_string(&input.params).unwrap_or_else(|_| "{}".into());
    db.query(|conn| {
        conn.execute(
            "INSERT INTO approvals(id, session_id, project_id, action, executable, args_json, cwd, target_paths_json, permissions_json, params_json, explanation, action_hash, status, created, expires)
             VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'pending', ?, ?)",
            params![
                id,
                input.session_id.trim(),
                input.project_id.trim(),
                action,
                input.executable.trim(),
                args_json,
                input.cwd.trim(),
                targets_json,
                perms_json,
                params_json,
                input.explanation.trim(),
                hash,
                now,
                expires
            ],
        )?;
        Ok(())
    })?;
    get(db, &id).ok_or_else(|| "Approval request was not saved.".into())
}

pub fn get(db: &Database, id: &str) -> Option<Approval> {
    expire_stale(db);
    db.query(|conn| {
        conn.query_row(&format!("SELECT {APPROVAL_COLS} FROM approvals WHERE id = ?"), params![id], row_to_approval)
            .optional_opt()
    })
    .ok()
    .flatten()
}

trait OptionalExt<T> {
    fn optional_opt(self) -> rusqlite::Result<Option<T>>;
}
impl<T> OptionalExt<T> for rusqlite::Result<T> {
    fn optional_opt(self) -> rusqlite::Result<Option<T>> {
        use rusqlite::OptionalExtension;
        self.optional()
    }
}

/// Agent/session actors can never approve anything, including their own requests.
fn actor_allowed(actor: &str, session_id: &str) -> bool {
    let a = actor.trim().to_lowercase();
    if a.is_empty() || a.starts_with("agent") || a.starts_with("session") || a.starts_with("runtime") {
        return false;
    }
    if !session_id.is_empty() && actor.trim() == session_id {
        return false;
    }
    true
}

/// Approves a pending, unexpired request. The approval is single-use and bound to its action hash.
pub fn decide(db: &Database, id: &str, approve: bool, actor: &str, note: &str) -> Result<Approval, String> {
    expire_stale(db);
    let current = get(db, id).ok_or_else(|| "Approval request not found.".to_string())?;
    if !actor_allowed(actor, &current.session_id) {
        return Err("Agents cannot approve their own operations.".into());
    }
    if current.status != "pending" {
        return Err(format!("Approval request is already {}.", current.status));
    }
    let status = if approve { "approved" } else { "rejected" };
    let now = now_ms();
    db.query(|conn| {
        Ok(conn.execute(
            "UPDATE approvals SET status = ?, decided_at = ?, decided_by = ?, decision_note = ? WHERE id = ? AND status = 'pending'",
            params![status, now, actor.trim(), note.trim(), id],
        )?)
    })?;
    audit::record(
        db,
        actor,
        if approve { "approval.approved" } else { "approval.rejected" },
        &format!("{} {} {}", current.action, current.executable, current.args.join(" ")),
        &current.project_id,
        status,
        &format!("id={} hash={}", current.id, &current.action_hash[..12.min(current.action_hash.len())]),
    );
    get(db, id).ok_or_else(|| "Approval request disappeared.".into())
}

pub fn cancel(db: &Database, id: &str, actor: &str) -> Result<Approval, String> {
    let current = get(db, id).ok_or_else(|| "Approval request not found.".to_string())?;
    if current.status != "pending" {
        return Err(format!("Only pending approvals can be cancelled (this one is {}).", current.status));
    }
    db.query(|conn| {
        Ok(conn.execute(
            "UPDATE approvals SET status = 'cancelled', decided_at = ?, decided_by = ? WHERE id = ? AND status = 'pending'",
            params![now_ms(), actor.trim(), id],
        )?)
    })?;
    get(db, id).ok_or_else(|| "Approval request disappeared.".into())
}

pub fn list_pending(db: &Database) -> Vec<Approval> {
    expire_stale(db);
    db.query(|conn| {
        let mut stmt = conn.prepare(&format!("SELECT {APPROVAL_COLS} FROM approvals WHERE status = 'pending' ORDER BY created ASC"))?;
        let rows = stmt.query_map([], row_to_approval)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

pub fn list_history(db: &Database, limit: i64) -> Vec<Approval> {
    expire_stale(db);
    db.query(|conn| {
        let mut stmt = conn.prepare(&format!("SELECT {APPROVAL_COLS} FROM approvals ORDER BY created DESC LIMIT ?"))?;
        let rows = stmt.query_map(params![limit.clamp(1, 500)], row_to_approval)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

/// Checks that an approved, unused request matches this exact operation and burns it (single use).
/// This is what backend commands call before doing anything sensitive on behalf of an agent.
pub fn verify_and_consume(db: &Database, input: &ApprovalInput) -> Result<Approval, String> {
    expire_stale(db);
    let hash = action_hash(input);
    let candidate: Option<Approval> = db
        .query(|conn| {
            conn.query_row(
                &format!("SELECT {APPROVAL_COLS} FROM approvals WHERE action_hash = ? AND status = 'approved' AND used_at IS NULL AND expires > ? ORDER BY decided_at ASC LIMIT 1"),
                params![hash, now_ms()],
                row_to_approval,
            )
            .optional()
        })
        .map_err(|e| e.to_string())?;
    let approval = candidate.ok_or_else(|| "This exact action has not been approved (or the approval was already used).".to_string())?;
    let now = now_ms();
    let changed = db
        .query(|conn| {
            Ok(conn.execute("UPDATE approvals SET used_at = ? WHERE id = ? AND used_at IS NULL", params![now, approval.id])?)
        })
        .map_err(|e| e.to_string())?;
    if changed != 1 {
        return Err("Approval was already consumed.".into());
    }
    get(db, &approval.id).ok_or_else(|| "Approval disappeared.".into())
}

pub fn has_approved_action(db: &Database, input: &ApprovalInput) -> bool {
    expire_stale(db);
    let hash = action_hash(input);
    db.query(|conn| {
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM approvals WHERE action_hash = ? AND status = 'approved' AND used_at IS NULL AND expires > ?",
            params![hash, now_ms()],
            |r| r.get(0),
        )?;
        Ok(count > 0)
    })
    .unwrap_or(false)
}

// permissions

pub fn set_permission(db: &Database, scope: &str, scope_id: &str, permission: &str, granted: bool) -> Result<(), String> {
    let scope = scope.trim();
    if !PERMISSION_SCOPES.contains(&scope) {
        return Err(format!("Unknown permission scope: {scope}"));
    }
    if permission.trim().is_empty() {
        return Err("Permission name is required.".into());
    }
    let now = now_ms();
    db.query(|conn| {
        conn.execute(
            "INSERT INTO permissions(scope, scope_id, permission, granted, created, updated) VALUES(?, ?, ?, ?, ?, ?)
             ON CONFLICT(scope, scope_id, permission) DO UPDATE SET granted = excluded.granted, updated = excluded.updated",
            params![scope, scope_id.trim(), permission.trim(), if granted { 1 } else { 0 }, now, now],
        )?;
        Ok(())
    })?;
    audit::record(db, "user", "permission.changed", &format!("{scope}:{scope_id}:{permission}"), "", if granted { "granted" } else { "denied" }, "");
    Ok(())
}

pub fn list_permissions(db: &Database) -> Vec<PermissionGrant> {
    db.query(|conn| {
        let mut stmt = conn.prepare("SELECT scope, scope_id, permission, granted FROM permissions ORDER BY scope, scope_id, permission")?;
        let rows = stmt.query_map([], |r| {
            Ok(PermissionGrant {
                scope: r.get(0)?,
                scope_id: r.get(1)?,
                permission: r.get(2)?,
                granted: r.get::<_, i64>(3)? != 0,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

/// Most-specific-wins permission check. Default is deny; a `false` row revokes an inherited grant.
pub fn permission_allowed(db: &Database, permission: &str, scopes: &[(&str, &str)]) -> bool {
    for (scope, scope_id) in scopes {
        let row: Option<i64> = db
            .query(|conn| {
                conn.query_row(
                    "SELECT granted FROM permissions WHERE scope = ? AND scope_id = ? AND permission = ?",
                    params![scope, scope_id, permission],
                    |r| r.get(0),
                )
                .optional()
            })
            .ok()
            .flatten();
        if let Some(v) = row {
            return v != 0;
        }
    }
    false
}

/// Standard scope chain for an agent session: session -> runtime -> project -> workspace -> app.
pub fn session_scope_chain<'a>(session_id: &'a str, runtime: &'a str, project_id: &'a str, workspace: &'a str) -> Vec<(&'static str, &'a str)> {
    vec![
        ("agent_session", session_id),
        ("runtime", runtime),
        ("project", project_id),
        ("workspace", workspace),
        ("application", "app"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(cmd: &str) -> ApprovalInput {
        ApprovalInput {
            session_id: "sess-1".into(),
            project_id: "p1".into(),
            action: "execute".into(),
            executable: "/bin/echo".into(),
            args: vec![cmd.into()],
            cwd: "/tmp/ws".into(),
            target_paths: vec![],
            permissions: vec!["process.exec".into()],
            params: json!({}),
            explanation: "test".into(),
            ttl_ms: Some(60_000),
        }
    }

    #[test]
    fn approval_binds_exact_action_and_is_single_use() {
        let db = Database::open_in_memory().unwrap();
        let req = create(&db, input("hello")).unwrap();
        assert!(verify_and_consume(&db, &input("hello")).is_err(), "pending must not pass");
        decide(&db, &req.id, true, "user", "ok").unwrap();
        assert!(verify_and_consume(&db, &input("rm -rf /")).is_err(), "different args must not pass");
        assert!(verify_and_consume(&db, &input("hello")).is_ok());
        assert!(verify_and_consume(&db, &input("hello")).is_err(), "approval is single-use");
    }

    #[test]
    fn rejection_expiration_and_self_approval_are_blocked() {
        let db = Database::open_in_memory().unwrap();
        let req = create(&db, input("a")).unwrap();
        assert!(decide(&db, &req.id, true, "agent:sess-1", "").is_err());
        assert!(decide(&db, &req.id, true, "sess-1", "").is_err());
        let rejected = decide(&db, &req.id, false, "user", "nope").unwrap();
        assert_eq!(rejected.status, "rejected");
        assert!(verify_and_consume(&db, &input("a")).is_err());

        let mut short = input("b");
        short.ttl_ms = Some(1000);
        let exp = create(&db, short).unwrap();
        db.query(|c| Ok(c.execute("UPDATE approvals SET expires = ? WHERE id = ?", params![now_ms() - 1, exp.id])?)).unwrap();
        assert_eq!(get(&db, &exp.id).unwrap().status, "expired");
        assert!(decide(&db, &exp.id, true, "user", "").is_err());
    }

    #[test]
    fn permissions_are_most_specific_and_default_deny() {
        let db = Database::open_in_memory().unwrap();
        let chain = session_scope_chain("s1", "claude", "p1", "/ws");
        assert!(!permission_allowed(&db, "process.exec", &chain));
        set_permission(&db, "project", "p1", "process.exec", true).unwrap();
        assert!(permission_allowed(&db, "process.exec", &chain));
        set_permission(&db, "agent_session", "s1", "process.exec", false).unwrap();
        assert!(!permission_allowed(&db, "process.exec", &chain), "session deny overrides project grant");
        assert!(set_permission(&db, "nonsense", "x", "y", true).is_err());
    }
}
