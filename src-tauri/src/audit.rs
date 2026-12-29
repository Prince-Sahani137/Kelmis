use crate::db::Database;
use crate::security::{now_ms, redact_secrets};
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AuditEntry {
    pub id: i64,
    pub ts: i64,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub workspace: String,
    pub outcome: String,
    pub detail: String,
}

/// Writes an audit row. Callers pass short summaries only — never prompts, terminal dumps or secrets.
pub fn record(db: &Database, actor: &str, action: &str, target: &str, workspace: &str, outcome: &str, detail: &str) {
    let clean = |s: &str, max: usize| -> String {
        let redacted = redact_secrets(s);
        redacted.chars().take(max).collect()
    };
    let _ = db.query(|conn| {
        conn.execute(
            "INSERT INTO audit_log(ts, actor, action, target, workspace, outcome, detail) VALUES(?, ?, ?, ?, ?, ?, ?)",
            params![now_ms(), clean(actor, 80), clean(action, 120), clean(target, 300), clean(workspace, 500), clean(outcome, 40), clean(detail, 500)],
        )?;
        Ok(())
    });
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct AuditQuery {
    pub action: Option<String>,
    pub workspace: Option<String>,
    pub actor: Option<String>,
    pub from_ts: Option<i64>,
    pub to_ts: Option<i64>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

fn row_to_entry(r: &rusqlite::Row<'_>) -> rusqlite::Result<AuditEntry> {
    Ok(AuditEntry {
        id: r.get(0)?,
        ts: r.get(1)?,
        actor: r.get(2)?,
        action: r.get(3)?,
        target: r.get(4)?,
        workspace: r.get(5)?,
        outcome: r.get(6)?,
        detail: r.get(7)?,
    })
}

/// Filtered, paginated audit history (newest first).
pub fn list(db: &Database, q: &AuditQuery) -> Vec<AuditEntry> {
    let mut sql = String::from("SELECT id, ts, actor, action, target, workspace, outcome, detail FROM audit_log WHERE 1=1");
    let mut args: Vec<String> = Vec::new();
    if let Some(a) = q.action.as_deref().filter(|s| !s.trim().is_empty()) {
        sql.push_str(" AND action = ?");
        args.push(a.trim().to_string());
    }
    if let Some(w) = q.workspace.as_deref().filter(|s| !s.trim().is_empty()) {
        sql.push_str(" AND workspace = ?");
        args.push(w.trim().to_string());
    }
    if let Some(a) = q.actor.as_deref().filter(|s| !s.trim().is_empty()) {
        sql.push_str(" AND actor = ?");
        args.push(a.trim().to_string());
    }
    if let Some(from) = q.from_ts {
        sql.push_str(" AND ts >= ?");
        args.push(from.to_string());
    }
    if let Some(to) = q.to_ts {
        sql.push_str(" AND ts <= ?");
        args.push(to.to_string());
    }
    sql.push_str(" ORDER BY ts DESC, id DESC LIMIT ? OFFSET ?");
    args.push(q.limit.unwrap_or(100).clamp(1, 500).to_string());
    args.push(q.offset.unwrap_or(0).max(0).to_string());
    db.query(|conn| {
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), row_to_entry)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

/// Retention: keep the newest `max_rows` audit entries.
pub fn prune(db: &Database, max_rows: i64) -> usize {
    let max_rows = max_rows.max(500);
    db.query(|conn| {
        let cutoff: Option<i64> = conn
            .query_row("SELECT id FROM audit_log ORDER BY id DESC LIMIT 1 OFFSET ?", params![max_rows], |r| r.get(0))
            .ok();
        if let Some(cutoff) = cutoff {
            conn.execute("DELETE FROM audit_log WHERE id <= ?", params![cutoff])?;
        }
        Ok(cutoff.is_some() as usize)
    })
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_filters_and_redacts_audit_entries() {
        let db = Database::open_in_memory().unwrap();
        record(&db, "user", "approval.approved", "cmd:ls", "/tmp/ws", "ok", "token=supersecret123");
        record(&db, "user", "agent.started", "s1", "/tmp/ws", "ok", "");
        let all = list(&db, &AuditQuery { workspace: Some("/tmp/ws".into()), ..Default::default() });
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(|e| !e.detail.contains("supersecret123")));
        let filtered = list(&db, &AuditQuery { action: Some("agent.started".into()), ..Default::default() });
        assert_eq!(filtered.len(), 1);
        let page = list(&db, &AuditQuery { limit: Some(1), offset: Some(1), ..Default::default() });
        assert_eq!(page.len(), 1);
    }
}
