//! Real, local-only telemetry. Nothing here is estimated or made up: every number is read
//! from SQLite, the OS, or /proc. Metrics the app cannot observe are reported as unavailable.
use crate::db::Database;
use crate::security::now_ms;
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Metric {
    pub id: i64,
    pub ts: i64,
    pub name: String,
    pub value: f64,
    pub unit: String,
    pub source: String,
    pub kind: String,
    pub provider: String,
    pub runtime: String,
    pub session_id: String,
    pub project_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CountItem {
    pub label: String,
    pub count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TelemetrySummary {
    pub generated_at: i64,
    pub db_bytes: i64,
    pub process_rss_bytes: i64,
    pub messages: i64,
    pub conversations: i64,
    pub sessions_total: i64,
    pub sessions_active: i64,
    pub sessions_by_runtime: Vec<CountItem>,
    pub sessions_by_state: Vec<CountItem>,
    pub events_total: i64,
    pub tool_calls: i64,
    pub shell_commands: i64,
    pub output_chars: i64,
    pub verification_runs: i64,
    pub verification_failed_checks: i64,
    pub checkpoints: i64,
    pub worktrees: i64,
    pub mcp_calls: i64,
    pub token_usage: Option<f64>,
    pub token_usage_note: String,
    pub context_usage: Option<f64>,
    pub context_usage_note: String,
    pub recent_metrics: Vec<Metric>,
}

#[allow(clippy::too_many_arguments)]
pub fn record_metric(
    db: &Database,
    name: &str,
    value: f64,
    unit: &str,
    source: &str,
    kind: &str,
    provider: &str,
    runtime: &str,
    session_id: &str,
    project_id: &str,
) {
    if name.trim().is_empty() || !value.is_finite() {
        return;
    }
    let _ = db.query(|conn| {
        conn.execute(
            "INSERT INTO metrics(ts, name, value, unit, source, kind, provider, runtime, session_id, project_id) VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![now_ms(), name.trim(), value, unit, source, kind, provider, runtime, session_id, project_id],
        )?;
        Ok(())
    });
}

fn row_to_metric(r: &rusqlite::Row<'_>) -> rusqlite::Result<Metric> {
    Ok(Metric {
        id: r.get(0)?,
        ts: r.get(1)?,
        name: r.get(2)?,
        value: r.get(3)?,
        unit: r.get(4)?,
        source: r.get(5)?,
        kind: r.get(6)?,
        provider: r.get(7)?,
        runtime: r.get(8)?,
        session_id: r.get(9)?,
        project_id: r.get(10)?,
    })
}

pub fn list_metrics(db: &Database, name: Option<&str>, limit: i64) -> Vec<Metric> {
    db.query(|conn| {
        let (sql, args): (String, Vec<String>) = match name.filter(|s| !s.trim().is_empty()) {
            Some(n) => (
                "SELECT id, ts, name, value, unit, source, kind, provider, runtime, session_id, project_id FROM metrics WHERE name = ? ORDER BY id DESC LIMIT ?".into(),
                vec![n.to_string(), limit.clamp(1, 1000).to_string()],
            ),
            None => (
                "SELECT id, ts, name, value, unit, source, kind, provider, runtime, session_id, project_id FROM metrics ORDER BY id DESC LIMIT ?".into(),
                vec![limit.clamp(1, 1000).to_string()],
            ),
        };
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), row_to_metric)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

fn scalar(db: &Database, sql: &str) -> i64 {
    db.query(|conn| conn.query_row(sql, [], |r| r.get::<_, i64>(0))).unwrap_or(0)
}

fn grouped(db: &Database, sql: &str) -> Vec<CountItem> {
    db.query(|conn| {
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| Ok(CountItem { label: r.get(0)?, count: r.get(1)? }))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

/// Reads the resident set size of this process from /proc (Linux). Zero means unavailable.
fn process_rss_bytes() -> i64 {
    #[cfg(target_os = "linux")]
    {
        if let Ok(raw) = std::fs::read_to_string("/proc/self/statm") {
            let mut parts = raw.split_whitespace();
            let _size = parts.next();
            if let Some(rss_pages) = parts.next().and_then(|p| p.parse::<i64>().ok()) {
                let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as i64;
                if page > 0 {
                    return rss_pages.saturating_mul(page);
                }
            }
        }
        0
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

pub fn summary(db: &Database) -> TelemetrySummary {
    let page_count = scalar(db, "SELECT COUNT(*) FROM pragma_page_count()");
    let page_size = scalar(db, "SELECT COUNT(*) FROM pragma_page_size()");
    // pragma_page_count returns a value, not rows; use dedicated scalar calls instead.
    let db_bytes = db
        .query(|conn| {
            let count: i64 = conn.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap_or(0);
            let size: i64 = conn.query_row("PRAGMA page_size", [], |r| r.get(0)).unwrap_or(0);
            Ok(count.saturating_mul(size))
        })
        .unwrap_or(page_count.saturating_mul(page_size));

    let sessions_total = scalar(db, "SELECT COUNT(*) FROM agent_sessions");
    let sessions_active = scalar(
        db,
        "SELECT COUNT(*) FROM agent_sessions WHERE state IN ('starting', 'running', 'idle', 'waiting_approval', 'blocked', 'stopping')",
    );
    let messages = scalar(db, "SELECT COUNT(*) FROM messages");
    let conversations = scalar(db, "SELECT COUNT(*) FROM conversations");
    let events_total = scalar(db, "SELECT COUNT(*) FROM events");
    let tool_calls = scalar(
        db,
        "SELECT COUNT(*) FROM events WHERE kind IN ('agent.tool_call.started', 'agent.tool_call.completed', 'agent.read', 'agent.write', 'agent.tool')",
    );
    let shell_commands = scalar(db, "SELECT COUNT(*) FROM events WHERE kind LIKE '%command%'");
    let output_chars = scalar(db, "SELECT COALESCE(SUM(length(text)), 0) FROM session_output");
    let verification_runs = scalar(db, "SELECT COUNT(*) FROM verification_runs");
    let verification_failed_checks = scalar(db, "SELECT COUNT(*) FROM verification_checks WHERE status IN ('failed', 'timed_out')");
    let checkpoints = scalar(db, "SELECT COUNT(*) FROM checkpoints");
    let worktrees = scalar(db, "SELECT COUNT(*) FROM worktrees WHERE state = 'active'");
    let mcp_calls = scalar(db, "SELECT COUNT(*) FROM mcp_audit WHERE action = 'tool_call'");

    let sessions_by_runtime = grouped(db, "SELECT runtime, COUNT(*) FROM agent_sessions GROUP BY runtime ORDER BY COUNT(*) DESC");
    let sessions_by_state = grouped(db, "SELECT state, COUNT(*) FROM agent_sessions GROUP BY state ORDER BY COUNT(*) DESC");

    // Token usage is real only if a provider reported it and it was recorded as a metric.
    let token_usage: Option<f64> = db
        .query(|conn| {
            let total: Option<f64> = conn
                .query_row("SELECT SUM(value) FROM metrics WHERE name IN ('tokens_in', 'tokens_out', 'tokens_total')", [], |r| r.get(0))
                .ok()
                .flatten();
            Ok(total)
        })
        .ok()
        .flatten();
    let token_usage_note = if token_usage.is_some() {
        "Reported by provider responses.".into()
    } else {
        "Unavailable — no provider response has reported token usage yet.".into()
    };

    // Context window usage is only real when a session reports it in its context payload.
    let context_usage: Option<f64> = db
        .query(|conn| {
            let mut stmt = conn.prepare("SELECT context_json FROM agent_sessions ORDER BY last_active DESC LIMIT 20")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            let mut best: Option<f64> = None;
            for raw in rows.flatten() {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(pct) = v.get("context_percent").and_then(|p| p.as_f64()) {
                        best = Some(best.map(|b: f64| b.max(pct)).unwrap_or(pct));
                    }
                }
            }
            Ok(best)
        })
        .ok()
        .flatten();
    let context_usage_note = if context_usage.is_some() {
        "Reported by active agent sessions.".into()
    } else {
        "Unavailable — runtimes do not expose context-window usage.".into()
    };

    TelemetrySummary {
        generated_at: now_ms(),
        db_bytes,
        process_rss_bytes: process_rss_bytes(),
        messages,
        conversations,
        sessions_total,
        sessions_active,
        sessions_by_runtime,
        sessions_by_state,
        events_total,
        tool_calls,
        shell_commands,
        output_chars,
        verification_runs,
        verification_failed_checks,
        checkpoints,
        worktrees,
        mcp_calls,
        token_usage,
        token_usage_note,
        context_usage,
        context_usage_note,
        recent_metrics: list_metrics(db, None, 100),
    }
}

pub fn prune(db: &Database, keep: i64) -> usize {
    let keep = keep.clamp(100, 100_000);
    db.query(|conn| {
        conn.execute(
            "DELETE FROM metrics WHERE id NOT IN (SELECT id FROM metrics ORDER BY id DESC LIMIT ?)",
            params![keep],
        )
    })
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_reports_real_counts() {
        let db = Database::open_in_memory().unwrap();
        db.query(|conn| {
            conn.execute("INSERT INTO conversations(id, title, project_id, created, updated) VALUES('c1', 't', '', 1, 1)", [])?;
            conn.execute("INSERT INTO messages(id, conversation_id, role, content, provider_id, model, created) VALUES('m1', 'c1', 'user', 'hi', '', '', 1)", [])?;
            Ok(())
        })
        .unwrap();
        record_metric(&db, "chat_response_chars", 12.0, "chars", "chat", "counter", "openai", "", "", "");
        record_metric(&db, "tokens_total", 40.0, "tokens", "provider", "counter", "openai", "", "", "");
        let s = summary(&db);
        assert_eq!(s.messages, 1);
        assert_eq!(s.conversations, 1);
        assert_eq!(s.token_usage, Some(40.0));
        assert!(s.process_rss_bytes > 0);
        assert_eq!(s.recent_metrics.len(), 2);
    }
}
