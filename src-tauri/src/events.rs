use crate::db::Database;
use crate::security::{now_ms, redact_secrets};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Emitter};

pub const APP_EVENT: &str = "kelmis-event";
const MAX_STRING: usize = 4000;
const DEFAULT_MAX_ROWS: i64 = 20_000;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AppEvent {
    pub id: String,
    pub seq: i64,
    pub ts: i64,
    pub kind: String,
    pub project_id: String,
    pub session_id: String,
    pub payload: Value,
}

fn cap(text: &str) -> String {
    if text.chars().count() <= MAX_STRING {
        text.to_string()
    } else {
        let mut s: String = text.chars().take(MAX_STRING).collect();
        s.push_str("…(truncated)");
        s
    }
}

/// Recursively redacts secrets and caps string sizes before anything hits disk or the UI.
pub fn sanitize_value(value: &Value) -> Value {
    match value {
        Value::String(s) => Value::String(cap(&redact_secrets(s))),
        Value::Array(items) => Value::Array(items.iter().map(sanitize_value).collect()),
        Value::Object(map) => Value::Object(map.iter().map(|(k, v)| (k.clone(), sanitize_value(v))).collect()),
        other => other.clone(),
    }
}

/// Persists an event and emits it to the frontend. The DB row is the replay source of truth.
pub fn emit(
    app: Option<&AppHandle>,
    db: &Database,
    kind: &str,
    project_id: &str,
    session_id: &str,
    payload: Value,
) -> AppEvent {
    let clean = sanitize_value(&payload);
    let id = uuid::Uuid::new_v4().to_string();
    let ts = now_ms();
    let payload_json = serde_json::to_string(&clean).unwrap_or_else(|_| "{}".into());
    let seq = db
        .query(|conn| {
            conn.execute(
                "INSERT INTO events(id, ts, kind, project_id, session_id, payload) VALUES(?, ?, ?, ?, ?, ?)",
                params![id, ts, kind, project_id, session_id, payload_json],
            )?;
            Ok(conn.last_insert_rowid())
        })
        .unwrap_or(0);
    let event = AppEvent {
        id,
        seq,
        ts,
        kind: kind.to_string(),
        project_id: project_id.to_string(),
        session_id: session_id.to_string(),
        payload: clean,
    };
    if let Some(app) = app {
        let _ = app.emit(APP_EVENT, &event);
    }
    event
}

fn row_to_event(r: &rusqlite::Row<'_>) -> rusqlite::Result<AppEvent> {
    let raw: String = r.get(6)?;
    Ok(AppEvent {
        seq: r.get(0)?,
        id: r.get(1)?,
        ts: r.get(2)?,
        kind: r.get(3)?,
        project_id: r.get(4)?,
        session_id: r.get(5)?,
        payload: serde_json::from_str(&raw).unwrap_or(Value::Null),
    })
}

/// Cursor-based reconnect query. Cursor is the last seen `seq`; 0 means "from the start".
pub fn list_since(
    db: &Database,
    cursor: i64,
    project_id: Option<&str>,
    session_id: Option<&str>,
    limit: i64,
) -> Vec<AppEvent> {
    let limit = limit.clamp(1, 1000);
    let mut sql = String::from("SELECT seq, id, ts, kind, project_id, session_id, payload FROM events WHERE seq > ?");
    let mut args: Vec<String> = vec![cursor.to_string()];
    if let Some(p) = project_id.filter(|s| !s.is_empty()) {
        sql.push_str(" AND project_id = ?");
        args.push(p.to_string());
    }
    if let Some(s) = session_id.filter(|s| !s.is_empty()) {
        sql.push_str(" AND session_id = ?");
        args.push(s.to_string());
    }
    sql.push_str(" ORDER BY seq ASC LIMIT ?");
    args.push(limit.to_string());
    db.query(|conn| {
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), row_to_event)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

/// Replay query: filters by project/session/time range and optionally event kinds.
pub fn replay(
    db: &Database,
    project_id: Option<&str>,
    session_id: Option<&str>,
    from_ts: Option<i64>,
    to_ts: Option<i64>,
    kinds: Option<&[String]>,
    limit: i64,
) -> Vec<AppEvent> {
    let limit = limit.clamp(1, 5000);
    let mut sql = String::from("SELECT seq, id, ts, kind, project_id, session_id, payload FROM events WHERE 1=1");
    let mut args: Vec<String> = Vec::new();
    if let Some(p) = project_id.filter(|s| !s.is_empty()) {
        sql.push_str(" AND project_id = ?");
        args.push(p.to_string());
    }
    if let Some(s) = session_id.filter(|s| !s.is_empty()) {
        sql.push_str(" AND session_id = ?");
        args.push(s.to_string());
    }
    if let Some(from) = from_ts {
        sql.push_str(" AND ts >= ?");
        args.push(from.to_string());
    }
    if let Some(to) = to_ts {
        sql.push_str(" AND ts <= ?");
        args.push(to.to_string());
    }
    if let Some(kinds) = kinds.filter(|k| !k.is_empty()) {
        let placeholders = vec!["?"; kinds.len()].join(",");
        sql.push_str(&format!(" AND kind IN ({placeholders})"));
        args.extend(kinds.iter().cloned());
    }
    sql.push_str(" ORDER BY seq ASC LIMIT ?");
    args.push(limit.to_string());
    db.query(|conn| {
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), row_to_event)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

/// Keeps event storage bounded: drops the oldest rows past `max_rows` (default 20k).
pub fn prune(db: &Database, max_rows: Option<i64>) -> usize {
    let max_rows = max_rows.unwrap_or(DEFAULT_MAX_ROWS).max(100);
    db.query(|conn| {
        let cutoff: Option<i64> = conn
            .query_row("SELECT seq FROM events ORDER BY seq DESC LIMIT 1 OFFSET ?", params![max_rows], |r| r.get(0))
            .ok();
        if let Some(cutoff) = cutoff {
            conn.execute("DELETE FROM events WHERE seq <= ?", params![cutoff])?;
        }
        Ok(cutoff.is_some() as usize)
    })
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn emits_redacted_events_and_supports_cursor_reconnect() {
        let db = Database::open_in_memory().unwrap();
        let a = emit(None, &db, "agent.started", "p1", "s1", json!({"note": "token=supersecret123", "nested": ["sk-1234567890abcdef"]}));
        let b = emit(None, &db, "task.updated", "p1", "s1", json!({"status": "running"}));
        emit(None, &db, "other.event", "p2", "s2", json!({}));
        assert!(a.seq > 0 && b.seq > a.seq);
        let raw = serde_json::to_string(&a.payload).unwrap();
        assert!(!raw.contains("supersecret123"));
        assert!(!raw.contains("sk-1234567890abcdef"));

        let since = list_since(&db, a.seq, Some("p1"), None, 100);
        assert_eq!(since.len(), 1);
        assert_eq!(since[0].id, b.id);
        let replay_events = replay(&db, Some("p1"), Some("s1"), None, None, Some(&["agent.started".into()]), 100);
        assert_eq!(replay_events.len(), 1);
    }

    #[test]
    fn prunes_old_events() {
        let db = Database::open_in_memory().unwrap();
        for i in 0..15 {
            emit(None, &db, "tick", "p1", "", json!({"i": i}));
        }
        assert_eq!(prune(&db, Some(100)), 0); // floor keeps at least 100 rows
        let kept = list_since(&db, 0, None, None, 1000);
        assert_eq!(kept.len(), 15);
    }
}
