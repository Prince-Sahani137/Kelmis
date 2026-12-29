use crate::agents::is_executable_file;
use crate::db::Database;
use crate::events;
use crate::security::{now_ms, redact_secrets, validate_workspace};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::AppHandle;

const MAX_HISTORY_BYTES: usize = 256 * 1024;
const MAX_CHUNK: usize = 16 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TerminalInfo {
    pub id: String,
    pub project_id: String,
    pub cwd: String,
    pub shell: String,
    pub state: String,
    pub pid: i64,
    pub exit_code: Option<i64>,
    pub created: i64,
    pub ended: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TerminalChunk {
    pub session_id: String,
    pub data: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TerminalExit {
    pub session_id: String,
    pub exit_code: Option<i64>,
}

struct TermSession {
    info: Mutex<TerminalInfo>,
    // Mutex so threads can share the terminal without beefing
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    child: Arc<Mutex<Box<dyn Child + Send + Sync>>>,
    history: Arc<Mutex<VecDeque<u8>>>,
    terminated: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct TerminalManager {
    sessions: Mutex<HashMap<String, Arc<TermSession>>>,
}

fn push_history(history: &Arc<Mutex<VecDeque<u8>>>, data: &[u8]) {
    let mut buf = history.lock().unwrap();
    for b in data {
        if buf.len() >= MAX_HISTORY_BYTES {
            buf.pop_front();
        }
        buf.push_back(*b);
    }
}

impl TerminalManager {
    pub fn list(&self) -> Vec<TerminalInfo> {
        self.sessions.lock().unwrap().values().map(|s| s.info.lock().unwrap().clone()).collect()
    }

    pub fn get(&self, id: &str) -> Option<TerminalInfo> {
        self.sessions.lock().unwrap().get(id).map(|s| s.info.lock().unwrap().clone())
    }

    pub fn history(&self, id: &str) -> Result<String, String> {
        let session = self.sessions.lock().unwrap().get(id).cloned().ok_or_else(|| "Terminal session not found.".to_string())?;
        let buf = session.history.lock().unwrap();
        let bytes: Vec<u8> = buf.iter().copied().collect();
        Ok(String::from_utf8_lossy(&bytes).to_string())
    }

    pub fn write_input(&self, id: &str, data: &str) -> Result<(), String> {
        let session = self.sessions.lock().unwrap().get(id).cloned().ok_or_else(|| "Terminal session not found.".to_string())?;
        if session.info.lock().unwrap().state != "running" {
            return Err("Terminal session has exited.".into());
        }
        let mut writer = session.writer.lock().unwrap();
        writer.write_all(data.as_bytes()).map_err(|e| format!("Could not write to terminal: {e}"))?;
        writer.flush().map_err(|e| format!("Could not flush terminal input: {e}"))
    }

    pub fn resize(&self, id: &str, rows: u16, cols: u16) -> Result<(), String> {
        let session = self.sessions.lock().unwrap().get(id).cloned().ok_or_else(|| "Terminal session not found.".to_string())?;
        let size = PtySize { rows: rows.clamp(2, 500), cols: cols.clamp(10, 1000), pixel_width: 0, pixel_height: 0 };
        let resized = session.master.lock().unwrap().resize(size).map_err(|e| format!("Could not resize terminal: {e}"));
        resized
    }

    /// Ctrl-C to the terminal's foreground process group (the shell handles it like a real keypress).
    pub fn interrupt(&self, id: &str) -> Result<(), String> {
        let session = self.sessions.lock().unwrap().get(id).cloned().ok_or_else(|| "Terminal session not found.".to_string())?;
        let pid = session.info.lock().unwrap().pid as i32;
        if pid > 0 {
            #[cfg(unix)]
            unsafe {
                libc::kill(-pid, libc::SIGINT);
            }
        }
        Ok(())
    }

    /// Terminates the PTY child and its process group. Only ever touches the pid we spawned.
    pub fn terminate(&self, id: &str) -> Result<(), String> {
        let session = self.sessions.lock().unwrap().get(id).cloned().ok_or_else(|| "Terminal session not found.".to_string())?;
        session.terminated.store(true, Ordering::Relaxed);
        let pid = session.info.lock().unwrap().pid as i32;
        if pid > 0 {
            #[cfg(unix)]
            unsafe {
                libc::kill(-pid, libc::SIGHUP);
                libc::kill(-pid, libc::SIGTERM);
            }
        }
        let mut child = session.child.lock().unwrap();
        let _ = child.kill();
        Ok(())
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let session = self.sessions.lock().unwrap().get(id).cloned().ok_or_else(|| "Terminal session not found.".to_string())?;
        if session.info.lock().unwrap().state == "running" {
            return Err("Terminate the terminal session before removing it.".into());
        }
        self.sessions.lock().unwrap().remove(id);
        Ok(())
    }

    pub fn terminate_all(&self) {
        let ids: Vec<String> = self.sessions.lock().unwrap().keys().cloned().collect();
        for id in ids {
            let _ = self.terminate(&id);
        }
    }

    pub fn active_pids(&self) -> Vec<(String, u32)> {
        self.sessions
            .lock()
            .unwrap()
            .values()
            .filter_map(|s| {
                let info = s.info.lock().unwrap();
                (info.state == "running" && info.pid > 0).then(|| (info.id.clone(), info.pid as u32))
            })
            .collect()
    }
}

pub fn default_shell() -> String {
    std::env::var("SHELL").ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "/bin/bash".into())
}

/// Spawns an interactive PTY shell inside a registered workspace. Nothing starts until this is called.
pub fn start_terminal(
    app: Option<AppHandle>,
    db: Arc<Database>,
    manager: Arc<TerminalManager>,
    project_id: &str,
    workspace: &Path,
    cwd: Option<&str>,
    shell_override: Option<&str>,
    rows: Option<u16>,
    cols: Option<u16>,
) -> Result<TerminalInfo, String> {
    let root = validate_workspace(&workspace.to_string_lossy())?;
    let cwd_path: PathBuf = match cwd.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(rel) => {
            let p = if Path::new(rel).is_absolute() { PathBuf::from(rel) } else { root.join(rel) };
            let canon = p.canonicalize().map_err(|_| "Working directory does not exist.".to_string())?;
            if !canon.starts_with(&root) || !canon.is_dir() {
                return Err("Working directory must be inside the workspace.".into());
            }
            canon
        }
        None => root.clone(),
    };
    let shell = shell_override.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(default_shell);
    let shell_path = PathBuf::from(&shell);
    if !shell_path.is_absolute() || !is_executable_file(&shell_path) {
        return Err("Shell must be an absolute path to an executable file.".into());
    }
    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize { rows: rows.unwrap_or(24).clamp(2, 500), cols: cols.unwrap_or(100).clamp(10, 1000), pixel_width: 0, pixel_height: 0 })
        .map_err(|e| format!("Could not open PTY: {e}"))?;
    let mut cmd = CommandBuilder::new(&shell_path);
    cmd.cwd(&cwd_path);
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    let child = pair.slave.spawn_command(cmd).map_err(|e| format!("Could not start shell: {e}"))?;
    drop(pair.slave);
    let pid = child.process_id().unwrap_or(0);
    let reader = pair.master.try_clone_reader().map_err(|e| format!("Could not read PTY: {e}"))?;
    let writer = pair.master.take_writer().map_err(|e| format!("Could not write PTY: {e}"))?;
    let id = uuid::Uuid::new_v4().to_string();
    let now = now_ms();
    let info = TerminalInfo {
        id: id.clone(),
        project_id: project_id.trim().to_string(),
        cwd: cwd_path.to_string_lossy().to_string(),
        shell: shell_path.to_string_lossy().to_string(),
        state: "running".into(),
        pid: pid as i64,
        exit_code: None,
        created: now,
        ended: None,
    };
    let _ = db.query(|conn| {
        conn.execute(
            "INSERT INTO terminal_sessions(id, project_id, cwd, shell, state, pid, created) VALUES(?, ?, ?, ?, 'running', ?, ?)",
            params![info.id, info.project_id, info.cwd, info.shell, info.pid, now],
        )?;
        Ok(())
    });
    let history = Arc::new(Mutex::new(VecDeque::new()));
    let terminated = Arc::new(AtomicBool::new(false));
    let session = Arc::new(TermSession {
        info: Mutex::new(info.clone()),
        master: Mutex::new(pair.master),
        writer: Arc::new(Mutex::new(writer)),
        child: Arc::new(Mutex::new(child)),
        history: history.clone(),
        terminated: terminated.clone(),
    });
    manager.sessions.lock().unwrap().insert(id.clone(), session.clone());
    events::emit(app.as_ref(), &db, "terminal.started", &info.project_id, &id, json!({"cwd": info.cwd, "shell": info.shell, "pid": pid}));

    // Reader thread: PTY reads are blocking, so keep them off the async runtime.
    let app_reader = app.clone();
    let db_reader = db.clone();
    let info_reader = info.clone();
    let history_reader = history.clone();
    std::thread::spawn(move || {
        let mut reader = reader;
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let chunk = &buf[..n];
                    push_history(&history_reader, chunk);
                    let clean = redact_secrets(&String::from_utf8_lossy(chunk));
                    let capped: String = clean.chars().take(MAX_CHUNK).collect();
                    if let Some(app) = app_reader.as_ref() {
                        let _ = tauri::Emitter::emit(app, "terminal-output", TerminalChunk { session_id: info_reader.id.clone(), data: capped.clone() });
                    }
                    events::emit(app_reader.as_ref(), &db_reader, "terminal.output", &info_reader.project_id, &info_reader.id, json!({"data": capped}));
                }
            }
        }
    });

    // Wait thread: updates state and emits exit event when the shell dies.
    let app_wait = app.clone();
    let db_wait = db.clone();
    let manager_wait = manager.clone();
    let id_wait = id.clone();
    let info_wait = info.clone();
    let child_wait = session.child.clone();
    std::thread::spawn(move || {
        let exit_code = {
            let mut child = child_wait.lock().unwrap();
            child.wait().ok().and_then(|s| s.exit_code().try_into().ok()).map(|c: i64| c)
        };
        let ended = now_ms();
        let _ = db_wait.query(|conn| {
            conn.execute(
                "UPDATE terminal_sessions SET state = 'exited', exit_code = ?, ended = ? WHERE id = ?",
                params![exit_code, ended, id_wait],
            )?;
            Ok(())
        });
        if let Some(s) = manager_wait.sessions.lock().unwrap().get(&id_wait) {
            let mut updated = s.info.lock().unwrap();
            updated.state = "exited".into();
            updated.exit_code = exit_code;
            updated.ended = Some(ended);
        }
        if let Some(app) = app_wait.as_ref() {
            let _ = tauri::Emitter::emit(app, "terminal-exit", TerminalExit { session_id: id_wait.clone(), exit_code });
        }
        events::emit(app_wait.as_ref(), &db_wait, "terminal.exited", &info_wait.project_id, &id_wait, json!({"exit_code": exit_code}));
    });

    Ok(info)
}

pub fn list_terminals(db: &Database, manager: &TerminalManager) -> Vec<TerminalInfo> {
    let live = manager.list();
    if !live.is_empty() {
        return live;
    }
    // Fall back to persisted history after a restart (they are all exited by then).
    db.query(|conn| {
        let mut stmt = conn.prepare("SELECT id, project_id, cwd, shell, state, pid, exit_code, created, ended FROM terminal_sessions ORDER BY created DESC LIMIT 50")?;
        let rows = stmt.query_map([], |r| {
            Ok(TerminalInfo {
                id: r.get(0)?,
                project_id: r.get(1)?,
                cwd: r.get(2)?,
                shell: r.get(3)?,
                state: r.get(4)?,
                pid: r.get(5)?,
                exit_code: r.get(6)?,
                created: r.get(7)?,
                ended: r.get(8)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

pub fn recover_on_startup(db: &Database) -> usize {
    db.query(|conn| {
        Ok(conn.execute(
            "UPDATE terminal_sessions SET state = 'exited', ended = COALESCE(ended, ?) WHERE state = 'running'",
            params![now_ms()],
        )?)
    })
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn interactive_terminal_runs_input_resize_and_exit() {
        let db = Arc::new(Database::open_in_memory().unwrap());
        let manager = Arc::new(TerminalManager::default());
        let ws = std::env::temp_dir().join(format!("nivora-term-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let info = start_terminal(None, db.clone(), manager.clone(), "p1", &ws, None, Some("/bin/sh"), Some(24), Some(80)).unwrap();
        assert_eq!(info.state, "running");
        manager.resize(&info.id, 40, 120).unwrap();
        manager.write_input(&info.id, "echo nivora_pty_test\r").unwrap();
        let mut found = false;
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(50));
            if manager.history(&info.id).unwrap().contains("nivora_pty_test") {
                found = true;
                break;
            }
        }
        assert!(found, "shell output should come back through the PTY");
        manager.write_input(&info.id, "exit\r").unwrap();
        let mut exited = false;
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(50));
            if manager.get(&info.id).map(|i| i.state == "exited").unwrap_or(false) {
                exited = true;
                break;
            }
        }
        assert!(exited, "shell should exit cleanly");
        manager.remove(&info.id).unwrap();
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn terminal_rejects_shells_outside_workspace_and_relative_shells() {
        let db = Arc::new(Database::open_in_memory().unwrap());
        let manager = Arc::new(TerminalManager::default());
        let ws = std::env::temp_dir().join(format!("nivora-term-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        assert!(start_terminal(None, db.clone(), manager.clone(), "p1", &ws, Some(".."), Some("/bin/sh"), None, None).is_err());
        assert!(start_terminal(None, db.clone(), manager.clone(), "p1", &ws, None, Some("sh"), None, None).is_err());
        assert!(start_terminal(None, db, manager, "p1", &ws, None, Some("/etc/passwd"), None, None).is_err());
        let _ = std::fs::remove_dir_all(&ws);
    }
}
