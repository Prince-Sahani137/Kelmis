use crate::security::now_ms;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    pub created: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub project_id: String,
    pub created: i64,
    pub updated: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConversationSummary {
    pub id: String,
    pub title: String,
    pub project_id: String,
    pub created: i64,
    pub updated: i64,
    pub message_count: i64,
    pub last_message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub conversation_id: String,
    pub role: String,
    pub content: String,
    pub provider_id: String,
    pub model: String,
    pub created: i64,
    #[serde(default)]
    pub activity: Vec<crate::agents::AgentEvent>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub base_url: String,
    pub enabled: bool,
    pub builtin: bool,
    pub requires_key: bool,
    pub created: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Memory {
    pub id: i64,
    pub text: String,
    pub category: String,
    pub project: String,
    pub pinned: bool,
    pub created: i64,
    pub updated: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McpServer {
    pub id: String,
    pub name: String,
    pub description: String,
    pub source: String,
    pub url: String,
    pub transport: String,
    pub publisher: String,
    pub version: String,
    pub auth: String,
    pub enabled: bool,
    pub status: String,
    pub created: i64,
    pub updated: i64,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args_json: String,
    #[serde(default)]
    pub env_json: String,
    #[serde(default)]
    pub checksum: String,
    #[serde(default)]
    pub manifest_json: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McpTool {
    pub server_id: String,
    pub name: String,
    pub description: String,
    pub schema: String,
    pub read_only: bool,
    pub allowed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentRun {
    pub id: String,
    pub harness: String,
    pub workspace: String,
    pub prompt: String,
    pub model: String,
    pub status: String,
    pub events_json: String,
    pub created: i64,
    pub updated: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MusicTrack {
    pub id: i64,
    pub path: String,
    pub title: String,
    pub artist: String,
    pub added: i64,
}

pub struct Database {
    conn: Mutex<Connection>,
}

/// (id, name, kind, base_url, enabled, default models)
type BuiltinProvider = (&'static str, &'static str, &'static str, &'static str, bool, &'static [&'static str]);

const BUILTIN_PROVIDERS: &[BuiltinProvider] = &[
    ("openai", "OpenAI", "openai", "https://api.openai.com/v1", true, &["gpt-4o", "gpt-4o-mini", "gpt-4.1", "gpt-4.1-mini", "o3", "o4-mini"]),
    ("anthropic", "Anthropic", "anthropic", "https://api.anthropic.com", true, &["claude-sonnet-4-5", "claude-opus-4-1", "claude-haiku-4-5"]),
    ("google", "Google Gemini", "gemini", "https://generativelanguage.googleapis.com", true, &["gemini-2.5-pro", "gemini-2.5-flash"]),
    ("openrouter", "OpenRouter", "openai", "https://openrouter.ai/api/v1", true, &["openai/gpt-4o-mini", "anthropic/claude-sonnet-4.5", "google/gemini-2.5-flash"]),
    ("groq", "Groq", "openai", "https://api.groq.com/openai/v1", true, &["llama-3.3-70b-versatile", "openai/gpt-oss-120b"]),
    ("ollama", "Ollama (local)", "openai", "http://127.0.0.1:11434/v1", false, &["llama3.2", "qwen2.5-coder"]),
    ("custom", "Custom endpoint", "openai", "", false, &[]),
];


struct Migration {
    version: i64,
    name: &'static str,
    sql: &'static str,
}

/// Baseline (v1) is the original schema, so databases created before versioning upgrade cleanly.
/// Every later migration is additive and runs in its own transaction; never edit a shipped migration.
const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "baseline",
        sql: r#"
            CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS projects(id TEXT PRIMARY KEY, name TEXT NOT NULL, path TEXT NOT NULL UNIQUE, created INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS conversations(id TEXT PRIMARY KEY, title TEXT NOT NULL, project_id TEXT NOT NULL DEFAULT '', created INTEGER NOT NULL, updated INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS messages(id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL, role TEXT NOT NULL, content TEXT NOT NULL, provider_id TEXT NOT NULL DEFAULT '', model TEXT NOT NULL DEFAULT '', created INTEGER NOT NULL);
            CREATE INDEX IF NOT EXISTS idx_messages_conversation ON messages(conversation_id, created);
            CREATE TABLE IF NOT EXISTS providers(id TEXT PRIMARY KEY, name TEXT NOT NULL, kind TEXT NOT NULL, base_url TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 1, builtin INTEGER NOT NULL DEFAULT 0, requires_key INTEGER NOT NULL DEFAULT 1, created INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS provider_models(provider_id TEXT NOT NULL, model TEXT NOT NULL, PRIMARY KEY(provider_id, model));
            CREATE TABLE IF NOT EXISTS memories(id INTEGER PRIMARY KEY AUTOINCREMENT, text TEXT NOT NULL, category TEXT NOT NULL DEFAULT 'fact', project TEXT NOT NULL DEFAULT '', pinned INTEGER NOT NULL DEFAULT 0, created INTEGER NOT NULL, updated INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS mcp_servers(id TEXT PRIMARY KEY, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '', source TEXT NOT NULL DEFAULT 'custom', url TEXT NOT NULL, transport TEXT NOT NULL DEFAULT 'streamable-http', publisher TEXT NOT NULL DEFAULT '', version TEXT NOT NULL DEFAULT '', auth TEXT NOT NULL DEFAULT 'none', enabled INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL DEFAULT 'installed', created INTEGER NOT NULL, updated INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS mcp_tools(server_id TEXT NOT NULL, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '', schema TEXT NOT NULL DEFAULT '{}', read_only INTEGER NOT NULL DEFAULT 0, allowed INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(server_id, name));
            CREATE TABLE IF NOT EXISTS agent_runs(id TEXT PRIMARY KEY, harness TEXT NOT NULL, workspace TEXT NOT NULL, prompt TEXT NOT NULL, model TEXT NOT NULL DEFAULT '', status TEXT NOT NULL, events_json TEXT NOT NULL DEFAULT '[]', created INTEGER NOT NULL, updated INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS music_tracks(id INTEGER PRIMARY KEY AUTOINCREMENT, path TEXT NOT NULL UNIQUE, title TEXT NOT NULL, artist TEXT NOT NULL DEFAULT '', added INTEGER NOT NULL);
        "#,
    },
    Migration {
        version: 2,
        name: "orchestration_foundation",
        sql: r#"
            CREATE INDEX IF NOT EXISTS idx_agent_runs_created ON agent_runs(created DESC);
            CREATE INDEX IF NOT EXISTS idx_memories_project ON memories(project);

            ALTER TABLE mcp_servers ADD COLUMN command TEXT NOT NULL DEFAULT '';
            ALTER TABLE mcp_servers ADD COLUMN args_json TEXT NOT NULL DEFAULT '[]';
            ALTER TABLE mcp_servers ADD COLUMN env_json TEXT NOT NULL DEFAULT '{}';
            ALTER TABLE mcp_servers ADD COLUMN checksum TEXT NOT NULL DEFAULT '';
            ALTER TABLE mcp_servers ADD COLUMN manifest_json TEXT NOT NULL DEFAULT '{}';

            CREATE TABLE IF NOT EXISTS events(
                seq INTEGER PRIMARY KEY AUTOINCREMENT,
                id TEXT NOT NULL UNIQUE,
                ts INTEGER NOT NULL,
                kind TEXT NOT NULL,
                project_id TEXT NOT NULL DEFAULT '',
                session_id TEXT NOT NULL DEFAULT '',
                payload TEXT NOT NULL DEFAULT '{}'
            );
            CREATE INDEX IF NOT EXISTS idx_events_project_seq ON events(project_id, seq);
            CREATE INDEX IF NOT EXISTS idx_events_session_seq ON events(session_id, seq);
            CREATE INDEX IF NOT EXISTS idx_events_ts ON events(ts);

            CREATE TABLE IF NOT EXISTS audit_log(
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                ts INTEGER NOT NULL,
                actor TEXT NOT NULL,
                action TEXT NOT NULL,
                target TEXT NOT NULL DEFAULT '',
                workspace TEXT NOT NULL DEFAULT '',
                outcome TEXT NOT NULL,
                detail TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_audit_ts ON audit_log(ts DESC);
            CREATE INDEX IF NOT EXISTS idx_audit_action ON audit_log(action, ts DESC);

            CREATE TABLE IF NOT EXISTS agent_sessions(
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL DEFAULT '',
                workspace TEXT NOT NULL,
                runtime TEXT NOT NULL,
                model TEXT NOT NULL DEFAULT '',
                working_dir TEXT NOT NULL,
                branch TEXT NOT NULL DEFAULT '',
                worktree_id TEXT NOT NULL DEFAULT '',
                state TEXT NOT NULL,
                pid INTEGER NOT NULL DEFAULT 0,
                exit_code INTEGER,
                permission_profile TEXT NOT NULL DEFAULT 'standard',
                mcp_access TEXT NOT NULL DEFAULT 'none',
                context_json TEXT NOT NULL DEFAULT '{}',
                metadata_json TEXT NOT NULL DEFAULT '{}',
                prompt TEXT NOT NULL DEFAULT '',
                created INTEGER NOT NULL,
                started INTEGER,
                ended INTEGER,
                last_active INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_agent_sessions_project ON agent_sessions(project_id, created DESC);
            CREATE INDEX IF NOT EXISTS idx_agent_sessions_state ON agent_sessions(state);

            CREATE TABLE IF NOT EXISTS session_output(
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id TEXT NOT NULL REFERENCES agent_sessions(id) ON DELETE CASCADE,
                ts INTEGER NOT NULL,
                stream TEXT NOT NULL,
                text TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_session_output_session ON session_output(session_id, id);

            CREATE TABLE IF NOT EXISTS terminal_sessions(
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL DEFAULT '',
                cwd TEXT NOT NULL,
                shell TEXT NOT NULL,
                state TEXT NOT NULL DEFAULT 'running',
                pid INTEGER NOT NULL DEFAULT 0,
                exit_code INTEGER,
                created INTEGER NOT NULL,
                ended INTEGER
            );

            CREATE TABLE IF NOT EXISTS approvals(
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL DEFAULT '',
                project_id TEXT NOT NULL DEFAULT '',
                action TEXT NOT NULL,
                executable TEXT NOT NULL DEFAULT '',
                args_json TEXT NOT NULL DEFAULT '[]',
                cwd TEXT NOT NULL DEFAULT '',
                target_paths_json TEXT NOT NULL DEFAULT '[]',
                permissions_json TEXT NOT NULL DEFAULT '[]',
                params_json TEXT NOT NULL DEFAULT '{}',
                explanation TEXT NOT NULL DEFAULT '',
                action_hash TEXT NOT NULL,
                status TEXT NOT NULL,
                created INTEGER NOT NULL,
                expires INTEGER NOT NULL,
                decided_at INTEGER,
                decided_by TEXT NOT NULL DEFAULT '',
                decision_note TEXT NOT NULL DEFAULT '',
                used_at INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_approvals_status ON approvals(status, expires);
            CREATE INDEX IF NOT EXISTS idx_approvals_hash ON approvals(action_hash);

            CREATE TABLE IF NOT EXISTS permissions(
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                scope TEXT NOT NULL,
                scope_id TEXT NOT NULL DEFAULT '',
                permission TEXT NOT NULL,
                granted INTEGER NOT NULL DEFAULT 1,
                created INTEGER NOT NULL,
                updated INTEGER NOT NULL,
                UNIQUE(scope, scope_id, permission)
            );

            CREATE TABLE IF NOT EXISTS tasks(
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL DEFAULT '',
                title TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                assigned_agent TEXT NOT NULL DEFAULT '',
                session_id TEXT NOT NULL DEFAULT '',
                priority INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL DEFAULT 'draft',
                created INTEGER NOT NULL,
                updated INTEGER NOT NULL,
                started INTEGER,
                ended INTEGER,
                retry_count INTEGER NOT NULL DEFAULT 0,
                max_retries INTEGER NOT NULL DEFAULT 2,
                error TEXT NOT NULL DEFAULT '',
                verification_status TEXT NOT NULL DEFAULT 'unverified',
                related_files_json TEXT NOT NULL DEFAULT '[]',
                parent_id TEXT NOT NULL DEFAULT '',
                requires_approval INTEGER NOT NULL DEFAULT 1,
                permission_profile TEXT NOT NULL DEFAULT 'standard',
                last_decision TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_tasks_project_status ON tasks(project_id, status, priority DESC);
            CREATE TABLE IF NOT EXISTS task_dependencies(
                task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
                depends_on TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
                PRIMARY KEY(task_id, depends_on)
            );
            CREATE TABLE IF NOT EXISTS scheduler_log(
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                ts INTEGER NOT NULL,
                task_id TEXT NOT NULL DEFAULT '',
                decision TEXT NOT NULL,
                reason TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_scheduler_log_ts ON scheduler_log(ts DESC);

            CREATE TABLE IF NOT EXISTS worktrees(
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL DEFAULT '',
                session_id TEXT NOT NULL DEFAULT '',
                path TEXT NOT NULL UNIQUE,
                branch TEXT NOT NULL,
                base_ref TEXT NOT NULL DEFAULT '',
                state TEXT NOT NULL DEFAULT 'active',
                created INTEGER NOT NULL,
                updated INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS conflicts(
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL DEFAULT '',
                kind TEXT NOT NULL,
                severity TEXT NOT NULL DEFAULT 'warning',
                message TEXT NOT NULL,
                files_json TEXT NOT NULL DEFAULT '[]',
                sessions_json TEXT NOT NULL DEFAULT '[]',
                detected INTEGER NOT NULL,
                resolved INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_conflicts_project ON conflicts(project_id, detected DESC);

            CREATE TABLE IF NOT EXISTS checkpoints(
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL DEFAULT '',
                description TEXT NOT NULL DEFAULT '',
                tags_json TEXT NOT NULL DEFAULT '[]',
                created INTEGER NOT NULL,
                git_commit TEXT NOT NULL DEFAULT '',
                git_branch TEXT NOT NULL DEFAULT '',
                sessions_json TEXT NOT NULL DEFAULT '[]',
                file_summary_json TEXT NOT NULL DEFAULT '{}',
                snapshot_bytes INTEGER NOT NULL DEFAULT 0,
                reason TEXT NOT NULL DEFAULT 'manual',
                excluded_json TEXT NOT NULL DEFAULT '[]',
                manifest_hash TEXT NOT NULL DEFAULT '',
                file_count INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_checkpoints_project ON checkpoints(project_id, created DESC);
            CREATE TABLE IF NOT EXISTS checkpoint_files(
                checkpoint_id TEXT NOT NULL REFERENCES checkpoints(id) ON DELETE CASCADE,
                relative TEXT NOT NULL,
                hash TEXT NOT NULL,
                size INTEGER NOT NULL,
                mode INTEGER NOT NULL DEFAULT 420,
                mtime INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY(checkpoint_id, relative)
            );

            CREATE TABLE IF NOT EXISTS verification_profiles(
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL DEFAULT '',
                name TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                checks_json TEXT NOT NULL DEFAULT '[]',
                created INTEGER NOT NULL,
                updated INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS verification_runs(
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL DEFAULT '',
                profile_id TEXT NOT NULL DEFAULT '',
                task_id TEXT NOT NULL DEFAULT '',
                session_id TEXT NOT NULL DEFAULT '',
                commit_sha TEXT NOT NULL DEFAULT '',
                checkpoint_id TEXT NOT NULL DEFAULT '',
                status TEXT NOT NULL,
                started INTEGER,
                ended INTEGER,
                created INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_verification_runs_project ON verification_runs(project_id, created DESC);
            CREATE TABLE IF NOT EXISTS verification_checks(
                id TEXT PRIMARY KEY,
                run_id TEXT NOT NULL REFERENCES verification_runs(id) ON DELETE CASCADE,
                check_id TEXT NOT NULL,
                name TEXT NOT NULL,
                program TEXT NOT NULL,
                args_json TEXT NOT NULL DEFAULT '[]',
                cwd TEXT NOT NULL DEFAULT '',
                status TEXT NOT NULL,
                exit_code INTEGER,
                timed_out INTEGER NOT NULL DEFAULT 0,
                cancelled INTEGER NOT NULL DEFAULT 0,
                duration_ms INTEGER NOT NULL DEFAULT 0,
                output TEXT NOT NULL DEFAULT '',
                error_output TEXT NOT NULL DEFAULT '',
                started INTEGER,
                ended INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_verification_checks_run ON verification_checks(run_id);

            CREATE TABLE IF NOT EXISTS mcp_server_permissions(
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                server_id TEXT NOT NULL,
                scope TEXT NOT NULL,
                scope_id TEXT NOT NULL DEFAULT '',
                allowed INTEGER NOT NULL DEFAULT 1,
                UNIQUE(server_id, scope, scope_id)
            );
            CREATE TABLE IF NOT EXISTS mcp_tool_permissions(
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                server_id TEXT NOT NULL,
                tool_name TEXT NOT NULL,
                scope TEXT NOT NULL,
                scope_id TEXT NOT NULL DEFAULT '',
                allowed INTEGER NOT NULL DEFAULT 1,
                requires_approval INTEGER NOT NULL DEFAULT 0,
                UNIQUE(server_id, tool_name, scope, scope_id)
            );
            CREATE TABLE IF NOT EXISTS mcp_audit(
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                ts INTEGER NOT NULL,
                server_id TEXT NOT NULL,
                tool_name TEXT NOT NULL DEFAULT '',
                action TEXT NOT NULL,
                outcome TEXT NOT NULL,
                detail TEXT NOT NULL DEFAULT '',
                duration_ms INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_mcp_audit_ts ON mcp_audit(ts DESC);

            CREATE TABLE IF NOT EXISTS skills(
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL DEFAULT 'skill',
                name TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                publisher TEXT NOT NULL DEFAULT '',
                version TEXT NOT NULL DEFAULT '0.0.0',
                source TEXT NOT NULL DEFAULT 'local',
                manifest_json TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                installed INTEGER NOT NULL DEFAULT 1,
                integrity TEXT NOT NULL DEFAULT '',
                project_id TEXT NOT NULL DEFAULT '',
                runtime_compat_json TEXT NOT NULL DEFAULT '[]',
                required_tools_json TEXT NOT NULL DEFAULT '[]',
                required_permissions_json TEXT NOT NULL DEFAULT '[]',
                created INTEGER NOT NULL,
                updated INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS skill_executions(
                id TEXT PRIMARY KEY,
                skill_id TEXT NOT NULL REFERENCES skills(id) ON DELETE CASCADE,
                project_id TEXT NOT NULL DEFAULT '',
                session_id TEXT NOT NULL DEFAULT '',
                status TEXT NOT NULL,
                started INTEGER NOT NULL,
                ended INTEGER,
                result_json TEXT NOT NULL DEFAULT '{}'
            );
            CREATE INDEX IF NOT EXISTS idx_skill_executions_skill ON skill_executions(skill_id, started DESC);

            CREATE TABLE IF NOT EXISTS metrics(
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                ts INTEGER NOT NULL,
                name TEXT NOT NULL,
                value REAL NOT NULL,
                unit TEXT NOT NULL,
                source TEXT NOT NULL,
                kind TEXT NOT NULL,
                provider TEXT NOT NULL DEFAULT '',
                runtime TEXT NOT NULL DEFAULT '',
                session_id TEXT NOT NULL DEFAULT '',
                project_id TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_metrics_name_ts ON metrics(name, ts DESC);
            CREATE INDEX IF NOT EXISTS idx_metrics_ts ON metrics(ts);
        "#,
    },
    Migration {
        version: 3,
        name: "message_activity",
        sql: r#"
            ALTER TABLE messages ADD COLUMN activity_json TEXT NOT NULL DEFAULT '[]';
        "#,
    },
];

impl Database {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("Could not create data folder: {e}"))?;
        }
        let conn = Connection::open(path).map_err(|e| format!("Could not open database: {e}"))?;
        let db = Self { conn: Mutex::new(conn) };
        db.migrate()?;
        Ok(db)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        let db = Self { conn: Mutex::new(conn) };
        db.migrate()?;
        Ok(db)
    }

    /// Runs `f` with the locked connection. Newer modules keep their SQL next to their logic.
    pub fn query<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, String> {
        let conn = self.conn.lock().unwrap();
        f(&conn).map_err(|e| format!("Database error: {e}"))
    }

    /// Runs `f` in a transaction; rolls back automatically if `f` returns an error.
    pub fn tx<T>(&self, f: impl FnOnce(&rusqlite::Transaction) -> rusqlite::Result<T>) -> Result<T, String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| format!("Database error: {e}"))?;
        let out = f(&tx).map_err(|e| format!("Database error: {e}"))?;
        tx.commit().map_err(|e| format!("Database error: {e}"))?;
        Ok(out)
    }

    fn migrate(&self) -> Result<(), String> {
        let mut conn = self.conn.lock().unwrap();
        // WAL + foreign keys are connection-level pragmas, so they sit outside the migration tx.
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")
            .map_err(|e| format!("Could not configure database: {e}"))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations(version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at INTEGER NOT NULL)",
        )
        .map_err(|e| format!("Could not create migration table: {e}"))?;

        let current: i64 = conn
            .query_row("SELECT COALESCE(MAX(version), 0) FROM schema_migrations", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        let pending: Vec<&Migration> = MIGRATIONS.iter().filter(|m| m.version > current).collect();
        if pending.is_empty() {
            return Self::seed_builtins(&conn);
        }

        // Additive migrations only; still take a cheap backup before touching an existing user DB.
        // Read the path straight off the held connection: `self.file_path()` would re-lock the mutex and deadlock.
        if current > 0 {
            let path = conn
                .query_row("PRAGMA database_list", [], |r| r.get::<_, String>(2))
                .ok()
                .filter(|p| !p.is_empty())
                .map(PathBuf::from);
            if let Some(path) = path {
                let backup = path.with_extension(format!("db.bak-v{current}"));
                if !backup.exists() {
                    let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)");
                    let _ = std::fs::copy(&path, &backup);
                }
            }
        }

        for m in pending {
            let tx = conn.transaction().map_err(|e| format!("Could not start migration {}: {e}", m.version))?;
            tx.execute_batch(m.sql).map_err(|e| format!("Migration {} ({}) failed: {e}", m.version, m.name))?;
            tx.execute(
                "INSERT INTO schema_migrations(version, name, applied_at) VALUES(?, ?, ?)",
                params![m.version, m.name, now_ms()],
            )
            .map_err(|e| format!("Could not record migration {}: {e}", m.version))?;
            tx.commit().map_err(|e| format!("Could not commit migration {}: {e}", m.version))?;
        }
        Self::seed_builtins(&conn)
    }

    fn seed_builtins(conn: &Connection) -> Result<(), String> {
        let now = now_ms();
        for (id, name, kind, base, requires_key, models) in BUILTIN_PROVIDERS {
            conn.execute(
                "INSERT OR IGNORE INTO providers(id, name, kind, base_url, enabled, builtin, requires_key, created) VALUES(?, ?, ?, ?, 1, 1, ?, ?)",
                params![id, name, kind, base, if *requires_key { 1 } else { 0 }, now],
            ).map_err(|e| e.to_string())?;
            for m in *models {
                conn.execute("INSERT OR IGNORE INTO provider_models(provider_id, model) VALUES(?, ?)", params![id, m])
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    pub fn schema_version(&self) -> i64 {
        self.query(|c| c.query_row("SELECT COALESCE(MAX(version), 0) FROM schema_migrations", [], |r| r.get(0)))
            .unwrap_or(0)
    }

    // settings

    pub fn get_setting(&self, key: &str) -> Option<String> {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT value FROM settings WHERE key = ?", params![key], |r| r.get(0)).optional().ok().flatten()
    }

    pub fn set_setting(&self, key: &str, value: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "INSERT INTO settings(key, value) VALUES(?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        );
    }

    // projects

    pub fn list_projects(&self) -> Vec<Project> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id, name, path, created FROM projects ORDER BY created ASC").unwrap();
        let rows = stmt.query_map([], |r| Ok(Project { id: r.get(0)?, name: r.get(1)?, path: r.get(2)?, created: r.get(3)? })).unwrap();
        rows.filter_map(|r| r.ok()).collect()
    }

    pub fn get_project(&self, id: &str) -> Option<Project> {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT id, name, path, created FROM projects WHERE id = ?", params![id], |r| {
            Ok(Project { id: r.get(0)?, name: r.get(1)?, path: r.get(2)?, created: r.get(3)? })
        }).optional().ok().flatten()
    }

    pub fn add_project(&self, id: &str, name: &str, path: &str) -> Result<Project, String> {
        let conn = self.conn.lock().unwrap();
        let now = now_ms();
        // Same folder added twice? ON CONFLICT(path) refreshes the name and keeps the original row (and its id).
        conn.execute(
            "INSERT INTO projects(id, name, path, created) VALUES(?, ?, ?, ?) ON CONFLICT(path) DO UPDATE SET name = excluded.name",
            params![id, name, path, now],
        ).map_err(|e| format!("Could not save project: {e}"))?;
        conn.query_row("SELECT id, name, path, created FROM projects WHERE path = ?", params![path], |r| {
            Ok(Project { id: r.get(0)?, name: r.get(1)?, path: r.get(2)?, created: r.get(3)? })
        }).map_err(|e| e.to_string())
    }

    pub fn remove_project(&self, id: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute("DELETE FROM projects WHERE id = ?", params![id]);
        let active: Option<String> = conn.query_row("SELECT value FROM settings WHERE key = 'active_project'", [], |r| r.get(0)).optional().ok().flatten();
        if active.as_deref() == Some(id) {
            let _ = conn.execute("DELETE FROM settings WHERE key = 'active_project'", []);
        }
    }

    // conversations & messages

    pub fn list_conversations(&self) -> Vec<ConversationSummary> {
        let conn = self.conn.lock().unwrap();
        // One query for the whole sidebar: message count and last-message preview ride along as subqueries, no N+1.
        let mut stmt = conn.prepare(
            "SELECT c.id, c.title, c.project_id, c.created, c.updated,
                    (SELECT COUNT(*) FROM messages m WHERE m.conversation_id = c.id),
                    COALESCE((SELECT m.content FROM messages m WHERE m.conversation_id = c.id ORDER BY m.created DESC, m.rowid DESC LIMIT 1), '')
             FROM conversations c ORDER BY c.updated DESC",
        ).unwrap();
        let rows = stmt.query_map([], |r| {
            let last: String = r.get(6)?;
            Ok(ConversationSummary {
                id: r.get(0)?, title: r.get(1)?, project_id: r.get(2)?, created: r.get(3)?, updated: r.get(4)?,
                message_count: r.get(5)?, last_message: last.chars().take(140).collect(),
            })
        }).unwrap();
        rows.filter_map(|r| r.ok()).collect()
    }

    pub fn get_conversation(&self, id: &str) -> Option<Conversation> {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT id, title, project_id, created, updated FROM conversations WHERE id = ?", params![id], |r| {
            Ok(Conversation { id: r.get(0)?, title: r.get(1)?, project_id: r.get(2)?, created: r.get(3)?, updated: r.get(4)? })
        }).optional().ok().flatten()
    }

    pub fn create_conversation(&self, id: &str, title: &str, project_id: &str) -> Conversation {
        let conn = self.conn.lock().unwrap();
        let now = now_ms();
        let _ = conn.execute(
            "INSERT INTO conversations(id, title, project_id, created, updated) VALUES(?, ?, ?, ?, ?)",
            params![id, title, project_id, now, now],
        );
        Conversation { id: id.into(), title: title.into(), project_id: project_id.into(), created: now, updated: now }
    }

    pub fn rename_conversation(&self, id: &str, title: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute("UPDATE conversations SET title = ?, updated = ? WHERE id = ?", params![title, now_ms(), id]);
    }

    pub fn delete_conversation(&self, id: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute("DELETE FROM messages WHERE conversation_id = ?", params![id]);
        let _ = conn.execute("DELETE FROM conversations WHERE id = ?", params![id]);
    }

    pub fn list_messages(&self, conversation_id: &str) -> Vec<Message> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id, conversation_id, role, content, provider_id, model, created, activity_json FROM messages WHERE conversation_id = ? ORDER BY created ASC, rowid ASC").unwrap();
        let rows = stmt.query_map(params![conversation_id], |r| {
            let raw: String = r.get(7)?;
            Ok(Message {
                id: r.get(0)?,
                conversation_id: r.get(1)?,
                role: r.get(2)?,
                content: r.get(3)?,
                provider_id: r.get(4)?,
                model: r.get(5)?,
                created: r.get(6)?,
                activity: serde_json::from_str(&raw).unwrap_or_default(),
            })
        }).unwrap();
        rows.filter_map(|r| r.ok()).collect()
    }

    pub fn add_message(&self, conversation_id: &str, role: &str, content: &str, provider_id: &str, model: &str) -> Message {
        self.add_message_with_activity(conversation_id, role, content, provider_id, model, &[])
    }

    pub fn add_message_with_activity(
        &self,
        conversation_id: &str,
        role: &str,
        content: &str,
        provider_id: &str,
        model: &str,
        activity: &[crate::agents::AgentEvent],
    ) -> Message {
        let conn = self.conn.lock().unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let now = now_ms();
        let activity_json = serde_json::to_string(activity).unwrap_or_else(|_| "[]".into());
        let _ = conn.execute(
            "INSERT INTO messages(id, conversation_id, role, content, provider_id, model, created, activity_json) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
            params![id, conversation_id, role, content, provider_id, model, now, activity_json],
        );
        let _ = conn.execute("UPDATE conversations SET updated = ? WHERE id = ?", params![now, conversation_id]);
        Message {
            id,
            conversation_id: conversation_id.into(),
            role: role.into(),
            content: content.into(),
            provider_id: provider_id.into(),
            model: model.into(),
            created: now,
            activity: activity.to_vec(),
        }
    }

    // providers

    pub fn list_providers(&self) -> Vec<Provider> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id, name, kind, base_url, enabled, builtin, requires_key, created FROM providers ORDER BY builtin DESC, created ASC").unwrap();
        let rows = stmt.query_map([], |r| {
            Ok(Provider { id: r.get(0)?, name: r.get(1)?, kind: r.get(2)?, base_url: r.get(3)?, enabled: r.get::<_, i64>(4)? != 0, builtin: r.get::<_, i64>(5)? != 0, requires_key: r.get::<_, i64>(6)? != 0, created: r.get(7)? })
        }).unwrap();
        rows.filter_map(|r| r.ok()).collect()
    }

    pub fn get_provider(&self, id: &str) -> Option<Provider> {
        self.list_providers().into_iter().find(|p| p.id == id)
    }

    pub fn save_provider(&self, id: &str, name: &str, kind: &str, base_url: &str, enabled: bool) -> Result<Provider, String> {
        let conn = self.conn.lock().unwrap();
        let existing: Option<(bool, bool, i64)> = conn.query_row(
            "SELECT builtin, requires_key, created FROM providers WHERE id = ?", params![id],
            |r| Ok((r.get::<_, i64>(0)? != 0, r.get::<_, i64>(1)? != 0, r.get(2)?)),
        ).optional().map_err(|e| e.to_string())?;
        let (builtin, requires_key, created) = existing.unwrap_or((false, false, now_ms()));
        conn.execute(
            "INSERT INTO providers(id, name, kind, base_url, enabled, builtin, requires_key, created) VALUES(?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, kind = excluded.kind, base_url = excluded.base_url, enabled = excluded.enabled",
            params![id, name, kind, base_url, if enabled { 1 } else { 0 }, if builtin { 1 } else { 0 }, if requires_key { 1 } else { 0 }, created],
        ).map_err(|e| format!("Could not save provider: {e}"))?;
        drop(conn);
        self.get_provider(id).ok_or_else(|| "Provider was not saved.".into())
    }

    pub fn delete_provider(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        let builtin: Option<i64> = conn.query_row("SELECT builtin FROM providers WHERE id = ?", params![id], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
        if builtin == Some(1) {
            return Err("Built-in providers cannot be deleted; disable them instead.".into());
        }
        conn.execute("DELETE FROM provider_models WHERE provider_id = ?", params![id]).map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM providers WHERE id = ?", params![id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn provider_models(&self, provider_id: &str) -> Vec<String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT model FROM provider_models WHERE provider_id = ? ORDER BY model COLLATE NOCASE").unwrap();
        let rows = stmt.query_map(params![provider_id], |r| r.get::<_, String>(0)).unwrap();
        rows.filter_map(|r| r.ok()).collect()
    }

    pub fn replace_provider_models(&self, provider_id: &str, models: &[String]) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute("DELETE FROM provider_models WHERE provider_id = ?", params![provider_id]);
        for m in models {
            let _ = conn.execute("INSERT OR IGNORE INTO provider_models(provider_id, model) VALUES(?, ?)", params![provider_id, m]);
        }
    }

    pub fn add_provider_model(&self, provider_id: &str, model: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute("INSERT OR IGNORE INTO provider_models(provider_id, model) VALUES(?, ?)", params![provider_id, model]);
    }

    // memories

    fn row_to_memory(r: &rusqlite::Row<'_>) -> rusqlite::Result<Memory> {
        Ok(Memory {
            id: r.get(0)?, text: r.get(1)?, category: r.get(2)?, project: r.get(3)?,
            pinned: r.get::<_, i64>(4)? != 0, created: r.get(5)?, updated: r.get(6)?,
        })
    }

    pub fn list_memories(&self) -> Vec<Memory> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id, text, category, project, pinned, created, updated FROM memories ORDER BY pinned DESC, updated DESC").unwrap();
        let rows = stmt.query_map([], Self::row_to_memory).unwrap();
        rows.filter_map(|r| r.ok()).collect()
    }

    pub fn get_memory(&self, id: i64) -> Option<Memory> {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT id, text, category, project, pinned, created, updated FROM memories WHERE id = ?", params![id], Self::row_to_memory).optional().ok().flatten()
    }

    pub fn add_memory(&self, text: &str, category: &str, project: &str, pinned: bool) -> Memory {
        let conn = self.conn.lock().unwrap();
        let now = now_ms();
        let _ = conn.execute(
            "INSERT INTO memories(text, category, project, pinned, created, updated) VALUES(?, ?, ?, ?, ?, ?)",
            params![text, category, project, if pinned { 1 } else { 0 }, now, now],
        );
        let id = conn.last_insert_rowid();
        drop(conn);
        self.get_memory(id).unwrap_or(Memory { id, text: text.into(), category: category.into(), project: project.into(), pinned, created: now, updated: now })
    }

    pub fn update_memory(&self, id: i64, text: &str, category: &str, project: &str, pinned: bool) -> Option<Memory> {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "UPDATE memories SET text = ?, category = ?, project = ?, pinned = ?, updated = ? WHERE id = ?",
            params![text, category, project, if pinned { 1 } else { 0 }, now_ms(), id],
        );
        drop(conn);
        self.get_memory(id)
    }

    pub fn delete_memory(&self, id: i64) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute("DELETE FROM memories WHERE id = ?", params![id]);
    }

    // MCP servers & tools

    fn row_to_mcp(r: &rusqlite::Row<'_>) -> rusqlite::Result<McpServer> {
        Ok(McpServer {
            id: r.get(0)?, name: r.get(1)?, description: r.get(2)?, source: r.get(3)?, url: r.get(4)?,
            transport: r.get(5)?, publisher: r.get(6)?, version: r.get(7)?, auth: r.get(8)?,
            enabled: r.get::<_, i64>(9)? != 0, status: r.get(10)?, created: r.get(11)?, updated: r.get(12)?,
            command: r.get(13)?, args_json: r.get(14)?, env_json: r.get(15)?, checksum: r.get(16)?, manifest_json: r.get(17)?,
        })
    }

    const MCP_COLS: &'static str = "id, name, description, source, url, transport, publisher, version, auth, enabled, status, created, updated, command, args_json, env_json, checksum, manifest_json";

    pub fn list_mcp_servers(&self) -> Vec<McpServer> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!("SELECT {} FROM mcp_servers ORDER BY name COLLATE NOCASE", Self::MCP_COLS)).unwrap();
        let rows = stmt.query_map([], Self::row_to_mcp).unwrap();
        rows.filter_map(|r| r.ok()).collect()
    }

    pub fn get_mcp_server(&self, id: &str) -> Option<McpServer> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(&format!("SELECT {} FROM mcp_servers WHERE id = ?", Self::MCP_COLS), params![id], Self::row_to_mcp).optional().ok().flatten()
    }

    pub fn save_mcp_server(&self, s: &McpServer) {
        let conn = self.conn.lock().unwrap();
        let now = now_ms();
        let _ = conn.execute(
            "INSERT INTO mcp_servers(id, name, description, source, url, transport, publisher, version, auth, enabled, status, created, updated, command, args_json, env_json, checksum, manifest_json)
             VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name, description=excluded.description, source=excluded.source, url=excluded.url, transport=excluded.transport, publisher=excluded.publisher, version=excluded.version, auth=excluded.auth, enabled=excluded.enabled, status=excluded.status, command=excluded.command, args_json=excluded.args_json, env_json=excluded.env_json, checksum=excluded.checksum, manifest_json=excluded.manifest_json, updated=excluded.updated",
            params![s.id, s.name, s.description, s.source, s.url, s.transport, s.publisher, s.version, s.auth, if s.enabled { 1 } else { 0 }, s.status, if s.created > 0 { s.created } else { now }, now, s.command, s.args_json, s.env_json, s.checksum, s.manifest_json],
        );
    }

    pub fn remove_mcp_server(&self, id: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute("DELETE FROM mcp_tools WHERE server_id = ?", params![id]);
        let _ = conn.execute("DELETE FROM mcp_servers WHERE id = ?", params![id]);
    }

    pub fn mcp_tools(&self, server_id: &str) -> Vec<McpTool> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT server_id, name, description, schema, read_only, allowed FROM mcp_tools WHERE server_id = ? ORDER BY name").unwrap();
        let rows = stmt.query_map(params![server_id], |r| {
            Ok(McpTool { server_id: r.get(0)?, name: r.get(1)?, description: r.get(2)?, schema: r.get(3)?, read_only: r.get::<_, i64>(4)? != 0, allowed: r.get::<_, i64>(5)? != 0 })
        }).unwrap();
        rows.filter_map(|r| r.ok()).collect()
    }

    pub fn save_mcp_tools(&self, server_id: &str, tools: &[McpTool]) {
        let mut conn = self.conn.lock().unwrap();
        let tx = match conn.transaction() { Ok(t) => t, Err(_) => return };
        // Re-save tools in a transaction and carry over the "allowed" flag for tools that still exist.
        let mut previous = std::collections::HashSet::new();
        if let Ok(mut stmt) = tx.prepare("SELECT name FROM mcp_tools WHERE server_id = ? AND allowed = 1") {
            if let Ok(rows) = stmt.query_map(params![server_id], |r| r.get::<_, String>(0)) {
                for r in rows.flatten() { previous.insert(r); }
            }
        }
        let _ = tx.execute("DELETE FROM mcp_tools WHERE server_id = ?", params![server_id]);
        if let Ok(mut stmt) = tx.prepare("INSERT OR REPLACE INTO mcp_tools(server_id, name, description, schema, read_only, allowed) VALUES(?, ?, ?, ?, ?, ?)") {
            for t in tools {
                let _ = stmt.execute(params![server_id, t.name, t.description.chars().take(500).collect::<String>(), t.schema, if t.read_only { 1 } else { 0 }, if previous.contains(&t.name) { 1 } else { 0 }]);
            }
        }
        let _ = tx.commit();
    }

    #[cfg(test)]
    pub fn set_mcp_tool_allowed(&self, server_id: &str, tool: &str, allowed: bool) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute("UPDATE mcp_tools SET allowed = ? WHERE server_id = ? AND name = ?", params![if allowed { 1 } else { 0 }, server_id, tool]);
    }

    // agent runs

    pub fn save_agent_run(&self, run: &AgentRun) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "INSERT INTO agent_runs(id, harness, workspace, prompt, model, status, events_json, created, updated) VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET status=excluded.status, events_json=excluded.events_json, updated=excluded.updated",
            params![run.id, run.harness, run.workspace, run.prompt, run.model, run.status, run.events_json, run.created, run.updated],
        );
    }

    fn row_to_run(r: &rusqlite::Row<'_>) -> rusqlite::Result<AgentRun> {
        Ok(AgentRun { id: r.get(0)?, harness: r.get(1)?, workspace: r.get(2)?, prompt: r.get(3)?, model: r.get(4)?, status: r.get(5)?, events_json: r.get(6)?, created: r.get(7)?, updated: r.get(8)? })
    }

    /// Marks runs left in the "running" state by a previous app instance as failed,
    /// so a crash or forced quit never leaves a phantom running agent in the UI.
    pub fn recover_interrupted_agent_runs(&self) {
        let running: Vec<AgentRun> = {
            let conn = self.conn.lock().unwrap();
            let mut stmt = conn
                .prepare("SELECT id, harness, workspace, prompt, model, status, events_json, created, updated FROM agent_runs WHERE status = 'running'")
                .unwrap();
            let rows = stmt.query_map([], Self::row_to_run).unwrap();
            rows.filter_map(|r| r.ok()).collect()
        };
        for mut run in running {
            let mut events: Vec<serde_json::Value> = serde_json::from_str(&run.events_json).unwrap_or_default();
            events.push(serde_json::json!({
                "kind": "error",
                "title": "Run interrupted",
                "text": "Nivora closed before this run finished.",
                "detail": "",
            }));
            run.events_json = serde_json::to_string(&events).unwrap_or_else(|_| "[]".into());
            run.status = "error".into();
            run.updated = now_ms();
            self.save_agent_run(&run);
        }
    }

    pub fn list_agent_runs(&self, limit: i64) -> Vec<AgentRun> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id, harness, workspace, prompt, model, status, events_json, created, updated FROM agent_runs ORDER BY created DESC LIMIT ?").unwrap();
        let rows = stmt.query_map(params![limit.clamp(1, 500)], Self::row_to_run).unwrap();
        rows.filter_map(|r| r.ok()).collect()
    }

    pub fn get_agent_run(&self, id: &str) -> Option<AgentRun> {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT id, harness, workspace, prompt, model, status, events_json, created, updated FROM agent_runs WHERE id = ?", params![id], Self::row_to_run).optional().ok().flatten()
    }

    pub fn delete_agent_run(&self, id: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute("DELETE FROM agent_runs WHERE id = ?", params![id]);
    }

    // music

    pub fn list_music_tracks(&self) -> Vec<MusicTrack> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id, path, title, artist, added FROM music_tracks ORDER BY id ASC").unwrap();
        let rows = stmt.query_map([], |r| Ok(MusicTrack { id: r.get(0)?, path: r.get(1)?, title: r.get(2)?, artist: r.get(3)?, added: r.get(4)? })).unwrap();
        rows.filter_map(|r| r.ok()).collect()
    }

    pub fn add_music_track(&self, path: &str, title: &str, artist: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute("INSERT OR IGNORE INTO music_tracks(path, title, artist, added) VALUES(?, ?, ?, ?)", params![path, title, artist, now_ms()]);
    }

    pub fn remove_music_track(&self, path: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute("DELETE FROM music_tracks WHERE path = ?", params![path]);
    }

    pub fn clear_music_tracks(&self) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute("DELETE FROM music_tracks", []);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_providers_and_manages_conversations() {
        let db = Database::open_in_memory().unwrap();
        let providers = db.list_providers();
        assert!(providers.iter().any(|p| p.id == "openai" && p.builtin && p.requires_key));
        assert!(providers.iter().any(|p| p.id == "ollama" && !p.requires_key));
        assert!(db.provider_models("openai").contains(&"gpt-4o".to_string()));

        let c = db.create_conversation("c1", "New chat", "");
        assert_eq!(db.get_conversation("c1").unwrap().title, "New chat");
        db.add_message("c1", "user", "hello", "", "");
        db.add_message("c1", "assistant", "hi there", "openai", "gpt-4o");
        let msgs = db.list_messages("c1");
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[1].model, "gpt-4o");
        let summaries = db.list_conversations();
        assert_eq!(summaries[0].message_count, 2);
        assert_eq!(summaries[0].last_message, "hi there");
        db.rename_conversation("c1", "Greeting");
        assert_eq!(db.get_conversation("c1").unwrap().title, "Greeting");
        db.delete_conversation("c1");
        assert!(db.get_conversation("c1").is_none());
        assert!(db.list_messages("c1").is_empty());
        let _ = c;
    }

    #[test]
    fn memories_mcp_agents_and_music_roundtrip() {
        let db = Database::open_in_memory().unwrap();
        let m = db.add_memory("Prefer dark mode", "preference", "", true);
        assert!(m.pinned);
        let updated = db.update_memory(m.id, "Prefer dark mode always", "preference", "p1", false).unwrap();
        assert_eq!(updated.text, "Prefer dark mode always");
        assert_eq!(updated.project, "p1");
        assert_eq!(db.list_memories().len(), 1);
        db.delete_memory(m.id);
        assert!(db.list_memories().is_empty());

        let server = McpServer { id: "s1".into(), name: "Test".into(), description: "".into(), source: "custom".into(), url: "https://example.com/mcp".into(), transport: "streamable-http".into(), publisher: "".into(), version: "".into(), auth: "none".into(), enabled: true, status: "connected".into(), created: 0, updated: 0, command: "".into(), args_json: "[]".into(), env_json: "{}".into(), checksum: "".into(), manifest_json: "{}".into() };
        db.save_mcp_server(&server);
        let tools = vec![McpTool { server_id: "s1".into(), name: "search".into(), description: "Search".into(), schema: "{}".into(), read_only: true, allowed: false }];
        db.save_mcp_tools("s1", &tools);
        db.set_mcp_tool_allowed("s1", "search", true);
        let loaded = db.mcp_tools("s1");
        assert_eq!(loaded.len(), 1);
        assert!(loaded[0].allowed);
        // Refreshing tools keeps the allow flag for tools that still exist.
        db.save_mcp_tools("s1", &tools);
        assert!(db.mcp_tools("s1")[0].allowed);
        db.remove_mcp_server("s1");
        assert!(db.mcp_tools("s1").is_empty());

        let run = AgentRun { id: "r1".into(), harness: "opencode".into(), workspace: "/tmp".into(), prompt: "fix".into(), model: "".into(), status: "running".into(), events_json: "[]".into(), created: 1, updated: 1 };
        db.save_agent_run(&run);
        db.save_agent_run(&AgentRun { status: "done".into(), events_json: "[{\"kind\":\"OUTPUT\"}]".into(), updated: 2, ..run.clone() });
        let loaded = db.get_agent_run("r1").unwrap();
        assert_eq!(loaded.status, "done");
        assert_eq!(db.list_agent_runs(10).len(), 1);
        db.delete_agent_run("r1");
        assert!(db.get_agent_run("r1").is_none());

        db.add_music_track("/music/a.mp3", "A", "Artist");
        db.add_music_track("/music/a.mp3", "A", "Artist");
        assert_eq!(db.list_music_tracks().len(), 1);
        db.remove_music_track("/music/a.mp3");
        assert!(db.list_music_tracks().is_empty());
    }

    #[test]
    fn upgrades_existing_database_without_deadlocking_and_keeps_activity() {
        let dir = std::env::temp_dir().join(format!("nivora-db-migrate-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("kelmis.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at INTEGER NOT NULL)").unwrap();
            for m in MIGRATIONS.iter().filter(|m| m.version <= 2) {
                conn.execute_batch(m.sql).unwrap();
                conn.execute("INSERT INTO schema_migrations(version, name, applied_at) VALUES(?, ?, 0)", params![m.version, m.name]).unwrap();
            }
        }
        let db = Database::open(&path).unwrap();
        assert_eq!(db.schema_version(), 3);
        assert!(path.with_extension("db.bak-v2").exists());

        db.create_conversation("c1", "Chat", "");
        let thought = crate::agents::AgentEvent { kind: crate::agents::AgentEventKind::Thought, title: "Thinking".into(), text: "real reasoning".into(), detail: String::new() };
        db.add_message_with_activity("c1", "assistant", "done", "openai", "gpt-4o", &[thought]);
        let msgs = db.list_messages("c1");
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].activity.len(), 1);
        assert_eq!(msgs[0].activity[0].kind, crate::agents::AgentEventKind::Thought);
        assert_eq!(msgs[0].activity[0].text, "real reasoning");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recovers_interrupted_agent_runs_on_startup() {
        let db = Database::open_in_memory().unwrap();
        let run = |id: &str, status: &str| AgentRun {
            id: id.into(), harness: "opencode".into(), workspace: "/tmp".into(), prompt: "fix".into(), model: "".into(),
            status: status.into(), events_json: "[]".into(), created: 1, updated: 1,
        };
        db.save_agent_run(&run("stale", "running"));
        db.save_agent_run(&run("finished", "done"));

        db.recover_interrupted_agent_runs();

        let stale = db.get_agent_run("stale").unwrap();
        assert_eq!(stale.status, "error");
        assert!(stale.events_json.contains("Run interrupted"));
        assert!(stale.events_json.contains("\"error\""));
        // Runs that already finished are left untouched.
        let finished = db.get_agent_run("finished").unwrap();
        assert_eq!(finished.status, "done");
        assert_eq!(finished.events_json, "[]");
        // Recovery is idempotent.
        db.recover_interrupted_agent_runs();
        assert_eq!(db.get_agent_run("stale").unwrap().events_json, stale.events_json);
    }
}
