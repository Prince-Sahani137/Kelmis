use crate::agents::is_executable_file;
use crate::audit;
use crate::db::Database;
use crate::events;
use crate::security::{now_ms, redact_secrets, validate_workspace};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::AppHandle;

pub const CHECK_STATUSES: &[&str] = &["queued", "running", "passed", "failed", "skipped", "cancelled", "timed_out"];
const MAX_OUTPUT_CHARS: usize = 256 * 1024;
const DEFAULT_TIMEOUT_MS: u64 = 120_000;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CheckSpec {
    pub id: String,
    pub name: String,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct VerificationProfile {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub description: String,
    pub checks: Vec<CheckSpec>,
    pub created: i64,
    pub updated: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct VerificationCheck {
    pub id: String,
    pub run_id: String,
    pub check_id: String,
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub status: String,
    pub exit_code: Option<i64>,
    pub timed_out: bool,
    pub cancelled: bool,
    pub duration_ms: i64,
    pub output: String,
    pub error_output: String,
    pub started: Option<i64>,
    pub ended: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct VerificationRun {
    pub id: String,
    pub project_id: String,
    pub profile_id: String,
    pub task_id: String,
    pub session_id: String,
    pub commit_sha: String,
    pub checkpoint_id: String,
    pub status: String,
    pub started: Option<i64>,
    pub ended: Option<i64>,
    pub created: i64,
    pub checks: Vec<VerificationCheck>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct VerificationSummary {
    pub run_id: String,
    pub status: String,
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub cancelled: usize,
    pub timed_out: usize,
    pub running: usize,
}

#[derive(Default)]
pub struct VerificationManager {
    cancels: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl VerificationManager {
    pub fn cancel(&self, run_id: &str) -> bool {
        if let Some(flag) = self.cancels.lock().unwrap().get(run_id) {
            flag.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    }
    pub fn cancel_all(&self) {
        for flag in self.cancels.lock().unwrap().values() {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

fn row_to_profile(r: &rusqlite::Row<'_>) -> rusqlite::Result<VerificationProfile> {
    let checks: String = r.get(4)?;
    Ok(VerificationProfile {
        id: r.get(0)?,
        project_id: r.get(1)?,
        name: r.get(2)?,
        description: r.get(3)?,
        checks: serde_json::from_str(&checks).unwrap_or_default(),
        created: r.get(5)?,
        updated: r.get(6)?,
    })
}

pub fn list_profiles(db: &Database, project_id: Option<&str>) -> Vec<VerificationProfile> {
    db.query(|conn| {
        let (sql, args): (String, Vec<String>) = match project_id.filter(|s| !s.trim().is_empty()) {
            Some(p) => ("SELECT id, project_id, name, description, checks_json, created, updated FROM verification_profiles WHERE project_id = ? OR project_id = '' ORDER BY name".into(), vec![p.to_string()]),
            None => ("SELECT id, project_id, name, description, checks_json, created, updated FROM verification_profiles ORDER BY name".into(), vec![]),
        };
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), row_to_profile)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

pub fn get_profile(db: &Database, id: &str) -> Option<VerificationProfile> {
    use rusqlite::OptionalExtension;
    db.query(|conn| {
        conn.query_row("SELECT id, project_id, name, description, checks_json, created, updated FROM verification_profiles WHERE id = ?", params![id], row_to_profile).optional()
    })
    .ok()
    .flatten()
}

pub fn save_profile(db: &Database, id: Option<&str>, project_id: &str, name: &str, description: &str, checks: &[CheckSpec]) -> Result<VerificationProfile, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err("Profile name must be between 1 and 100 characters.".into());
    }
    if checks.is_empty() {
        return Err("A verification profile needs at least one check.".into());
    }
    for c in checks {
        if c.program.trim().is_empty() || c.program.contains('\0') {
            return Err("Each check needs a program.".into());
        }
        if c.args.iter().any(|a| a.contains('\0')) {
            return Err("Check arguments cannot contain NUL bytes.".into());
        }
    }
    let checks_json = serde_json::to_string(checks).map_err(|e| e.to_string())?;
    let existing = id.and_then(|i| get_profile(db, i));
    let now = now_ms();
    let pid = existing.as_ref().map(|p| p.id.clone()).unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let created = existing.as_ref().map(|p| p.created).unwrap_or(now);
    db.query(|conn| {
        conn.execute(
            "INSERT INTO verification_profiles(id, project_id, name, description, checks_json, created, updated) VALUES(?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET project_id=excluded.project_id, name=excluded.name, description=excluded.description, checks_json=excluded.checks_json, updated=excluded.updated",
            params![pid, project_id.trim(), name, description.trim(), checks_json, created, now],
        )?;
        Ok(())
    })?;
    get_profile(db, &pid).ok_or_else(|| "Profile was not saved.".into())
}

pub fn delete_profile(db: &Database, id: &str) -> Result<(), String> {
    let changed = db.query(|conn| Ok(conn.execute("DELETE FROM verification_profiles WHERE id = ?", params![id])?)).map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("Verification profile not found.".into());
    }
    Ok(())
}

fn resolve_program(program: &str) -> Result<PathBuf, String> {
    let p = program.trim();
    if p.is_empty() {
        return Err("Program is required.".into());
    }
    let path = if p.contains('/') {
        let candidate = PathBuf::from(p);
        if !candidate.is_absolute() {
            return Err(format!("Program path must be absolute: {p}"));
        }
        candidate
    } else {
        which::which(p).map_err(|_| format!("Executable not found on PATH: {p}"))?
    };
    if !is_executable_file(&path) {
        return Err(format!("Not an executable file: {}", path.display()));
    }
    Ok(path)
}

fn resolve_cwd(root: &Path, cwd: Option<&str>) -> Result<PathBuf, String> {
    match cwd.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        None => Ok(root.to_path_buf()),
        Some(rel) => {
            let p = Path::new(rel);
            if p.is_absolute() {
                return Err("Check working directory must be relative to the workspace.".into());
            }
            let candidate = root.join(p).canonicalize().map_err(|_| format!("Check working directory does not exist: {rel}"))?;
            if !candidate.starts_with(root) || !candidate.is_dir() {
                return Err("Check working directory escapes the workspace.".into());
            }
            Ok(candidate)
        }
    }
}

struct CheckOutcome {
    status: String,
    exit_code: Option<i64>,
    timed_out: bool,
    cancelled: bool,
    duration_ms: i64,
    output: String,
    error_output: String,
}

fn read_capped<R: Read + Send + 'static>(mut reader: R) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut kept: Vec<u8> = Vec::new();
        let mut buf = [0u8; 8192];
        let mut truncated = false;
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if kept.len() < MAX_OUTPUT_CHARS {
                        let take = (MAX_OUTPUT_CHARS - kept.len()).min(n);
                        kept.extend_from_slice(&buf[..take]);
                        if take < n {
                            truncated = true;
                        }
                    } else {
                        truncated = true;
                    }
                }
            }
        }
        let mut s = String::from_utf8_lossy(&kept).to_string();
        if truncated {
            s.push_str("\n… (output truncated)");
        }
        s
    })
}

/// Runs one check with no shell in between: explicit executable + argv, timeout, cancellation, capped output.
fn run_check_blocking(program: &Path, args: &[String], cwd: &Path, timeout_ms: u64, cancel: Arc<AtomicBool>) -> CheckOutcome {
    let started = Instant::now();
    let mut cmd = Command::new(program);
    cmd.args(args).current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return CheckOutcome {
                status: "failed".into(),
                exit_code: None,
                timed_out: false,
                cancelled: false,
                duration_ms: started.elapsed().as_millis() as i64,
                output: String::new(),
                error_output: format!("Could not start check: {e}"),
            }
        }
    };
    let out_handle = child.stdout.take().map(read_capped);
    let err_handle = child.stderr.take().map(read_capped);
    let pid = child.id();
    let deadline = started + Duration::from_millis(timeout_ms.clamp(50, 600_000));
    let mut timed_out = false;
    let mut cancelled = false;
    let mut status = None;
    loop {
        match child.try_wait() {
            Ok(Some(s)) => {
                status = Some(s);
                break;
            }
            Ok(None) => {
                if cancel.load(Ordering::Relaxed) {
                    cancelled = true;
                    kill_group(pid);
                    let _ = child.kill();
                    status = child.wait().ok();
                    break;
                }
                if Instant::now() >= deadline {
                    timed_out = true;
                    kill_group(pid);
                    let _ = child.kill();
                    status = child.wait().ok();
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => break,
        }
    }
    let output = out_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    let error_output = err_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    let exit_code = status.and_then(|s| s.code()).map(|c| c as i64);
    let final_status = if cancelled {
        "cancelled"
    } else if timed_out {
        "timed_out"
    } else if exit_code == Some(0) {
        "passed"
    } else {
        "failed"
    };
    CheckOutcome {
        status: final_status.into(),
        exit_code,
        timed_out,
        cancelled,
        duration_ms: started.elapsed().as_millis() as i64,
        output: redact_secrets(&output),
        error_output: redact_secrets(&error_output),
    }
}

fn kill_group(pid: u32) {
    if pid == 0 {
        return;
    }
    #[cfg(unix)]
    unsafe {
        libc::kill(-(pid as i32), libc::SIGTERM);
        std::thread::sleep(Duration::from_millis(150));
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
}

fn overall_status(checks: &[VerificationCheck]) -> &'static str {
    if checks.iter().any(|c| c.status == "running" || c.status == "queued") {
        return "running";
    }
    if checks.iter().any(|c| c.status == "failed") {
        return "failed";
    }
    if checks.iter().any(|c| c.status == "timed_out") {
        return "timed_out";
    }
    if checks.iter().any(|c| c.status == "cancelled") {
        return "cancelled";
    }
    "passed"
}

fn row_to_check(r: &rusqlite::Row<'_>) -> rusqlite::Result<VerificationCheck> {
    let args: String = r.get(5)?;
    Ok(VerificationCheck {
        id: r.get(0)?,
        run_id: r.get(1)?,
        check_id: r.get(2)?,
        name: r.get(3)?,
        program: r.get(4)?,
        args: serde_json::from_str(&args).unwrap_or_default(),
        cwd: r.get(6)?,
        status: r.get(7)?,
        exit_code: r.get(8)?,
        timed_out: r.get::<_, i64>(9)? != 0,
        cancelled: r.get::<_, i64>(10)? != 0,
        duration_ms: r.get(11)?,
        output: r.get(12)?,
        error_output: r.get(13)?,
        started: r.get(14)?,
        ended: r.get(15)?,
    })
}

fn checks_for_run(db: &Database, run_id: &str) -> Vec<VerificationCheck> {
    db.query(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, run_id, check_id, name, program, args_json, cwd, status, exit_code, timed_out, cancelled, duration_ms, output, error_output, started, ended
             FROM verification_checks WHERE run_id = ? ORDER BY rowid",
        )?;
        let rows = stmt.query_map(params![run_id], row_to_check)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

pub fn get_run(db: &Database, run_id: &str) -> Option<VerificationRun> {
    use rusqlite::OptionalExtension;
    let mut run = db
        .query(|conn| {
            conn.query_row(
                "SELECT id, project_id, profile_id, task_id, session_id, commit_sha, checkpoint_id, status, started, ended, created FROM verification_runs WHERE id = ?",
                params![run_id],
                |r| {
                    Ok(VerificationRun {
                        id: r.get(0)?,
                        project_id: r.get(1)?,
                        profile_id: r.get(2)?,
                        task_id: r.get(3)?,
                        session_id: r.get(4)?,
                        commit_sha: r.get(5)?,
                        checkpoint_id: r.get(6)?,
                        status: r.get(7)?,
                        started: r.get(8)?,
                        ended: r.get(9)?,
                        created: r.get(10)?,
                        checks: Vec::new(),
                    })
                },
            )
            .optional()
        })
        .ok()
        .flatten()?;
    run.checks = checks_for_run(db, run_id);
    Some(run)
}

pub fn list_runs(db: &Database, project_id: Option<&str>, limit: i64) -> Vec<VerificationRun> {
    let ids: Vec<String> = db
        .query(|conn| {
            let (sql, args): (String, Vec<String>) = match project_id.filter(|s| !s.trim().is_empty()) {
                Some(p) => ("SELECT id FROM verification_runs WHERE project_id = ? ORDER BY created DESC LIMIT ?".into(), vec![p.to_string(), limit.clamp(1, 200).to_string()]),
                None => ("SELECT id FROM verification_runs ORDER BY created DESC LIMIT ?".into(), vec![limit.clamp(1, 200).to_string()]),
            };
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), |r| r.get::<_, String>(0))?;
            Ok(rows.filter_map(|r| r.ok()).collect())
        })
        .unwrap_or_default();
    ids.into_iter().filter_map(|id| get_run(db, &id)).collect()
}

pub fn summarize(run: &VerificationRun) -> VerificationSummary {
    let count = |s: &str| run.checks.iter().filter(|c| c.status == s).count();
    VerificationSummary {
        run_id: run.id.clone(),
        status: run.status.clone(),
        passed: count("passed"),
        failed: count("failed"),
        skipped: count("skipped"),
        cancelled: count("cancelled"),
        timed_out: count("timed_out"),
        running: count("running") + count("queued"),
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_run(
    app: Option<AppHandle>,
    db: Arc<Database>,
    manager: Arc<VerificationManager>,
    project_id: &str,
    workspace: &Path,
    profile_id: &str,
    profile_name: &str,
    task_id: &str,
    session_id: &str,
    commit_sha: &str,
    checkpoint_id: &str,
    checks: Vec<(CheckSpec, PathBuf, PathBuf)>,
) -> Result<VerificationRun, String> {
    let root = validate_workspace(&workspace.to_string_lossy())?;
    let run_id = uuid::Uuid::new_v4().to_string();
    let now = now_ms();
    let check_rows: Vec<(String, &CheckSpec, &PathBuf, &PathBuf)> = checks
        .iter()
        .enumerate()
        .map(|(i, (spec, program, cwd))| (format!("{run_id}-{i}"), spec, program, cwd))
        .collect();
    db.tx(|tx| {
        tx.execute(
            "INSERT INTO verification_runs(id, project_id, profile_id, task_id, session_id, commit_sha, checkpoint_id, status, started, created) VALUES(?, ?, ?, ?, ?, ?, ?, 'running', ?, ?)",
            params![run_id, project_id.trim(), profile_id, task_id.trim(), session_id.trim(), commit_sha.trim(), checkpoint_id.trim(), now, now],
        )?;
        for (row_id, spec, _program, cwd) in &check_rows {
            tx.execute(
                "INSERT INTO verification_checks(id, run_id, check_id, name, program, args_json, cwd, status) VALUES(?, ?, ?, ?, ?, ?, ?, 'queued')",
                params![
                    row_id,
                    run_id,
                    spec.id,
                    spec.name,
                    spec.program,
                    serde_json::to_string(&spec.args).unwrap_or_else(|_| "[]".into()),
                    cwd.to_string_lossy()
                ],
            )?;
        }
        Ok(())
    })?;
    let cancel = Arc::new(AtomicBool::new(false));
    manager.cancels.lock().unwrap().insert(run_id.clone(), cancel.clone());
    audit::record(&db, "user", "verification.started", &run_id, &root.to_string_lossy(), "ok", profile_name);
    events::emit(app.as_ref(), &db, "verification.started", project_id, session_id, json!({"run_id": run_id, "profile": profile_name, "task_id": task_id}));

    let app_task = app.clone();
    let db_task = db.clone();
    let manager_task = manager.clone();
    let run_id_task = run_id.clone();
    let project_id_task = project_id.to_string();
    let session_id_task = session_id.to_string();
    let task_id_task = task_id.to_string();
    let owned: Vec<(String, CheckSpec, PathBuf, PathBuf)> = checks.into_iter().map(|(s, p, c)| (s.id.clone(), s, p, c)).collect();
    let run_id_rows = run_id.clone();
    // the background thread needs its own copy, borrowing would not survive
    let profile_task = profile_name.to_string();
    // plain thread: this also gets called from places with no tokio runtime
    std::thread::spawn(move || {
        let mut index = 0usize;
        for (_, spec, program, cwd) in owned {
            let row_id = format!("{run_id_rows}-{index}");
            index += 1;
            let started = now_ms();
            let _ = db_task.query(|conn| {
                conn.execute("UPDATE verification_checks SET status = 'running', started = ? WHERE id = ?", params![started, row_id])?;
                Ok(())
            });
            events::emit(app_task.as_ref(), &db_task, "verification.check.started", &project_id_task, &session_id_task, json!({"run_id": run_id_rows, "check_id": spec.id, "name": spec.name}));
            let outcome = run_check_blocking(&program, &spec.args, &cwd, spec.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS), cancel.clone());
            let ended = now_ms();
            let _ = db_task.query(|conn| {
                conn.execute(
                    "UPDATE verification_checks SET status = ?, exit_code = ?, timed_out = ?, cancelled = ?, duration_ms = ?, output = ?, error_output = ?, ended = ? WHERE id = ?",
                    params![
                        outcome.status,
                        outcome.exit_code,
                        outcome.timed_out as i64,
                        outcome.cancelled as i64,
                        outcome.duration_ms,
                        outcome.output,
                        outcome.error_output,
                        ended,
                        row_id
                    ],
                )?;
                Ok(())
            });
            events::emit(
                app_task.as_ref(),
                &db_task,
                "verification.check.completed",
                &project_id_task,
                &session_id_task,
                json!({"run_id": run_id_rows, "check_id": spec.id, "name": spec.name, "status": outcome.status, "exit_code": outcome.exit_code, "duration_ms": outcome.duration_ms}),
            );
        }
        let checks = checks_for_run(&db_task, &run_id_rows);
        let status = overall_status(&checks);
        let _ = db_task.query(|conn| {
            conn.execute("UPDATE verification_runs SET status = ?, ended = ? WHERE id = ?", params![status, now_ms(), run_id_rows])?;
            Ok(())
        });
        manager_task.cancels.lock().unwrap().remove(&run_id_rows);
        audit::record(&db_task, "system", "verification.finished", &run_id_rows, "", status, &profile_task);
        events::emit(app_task.as_ref(), &db_task, "verification.completed", &project_id_task, &session_id_task, json!({"run_id": run_id_rows, "status": status, "task_id": task_id_task}));
        if !task_id_task.trim().is_empty() {
            let _ = crate::tasks::update_verification_status(&db_task, &task_id_task, status);
        }
    });
    get_run(&db, &run_id).ok_or_else(|| "Verification run was not saved.".into())
}

/// Validates profile checks, then starts a run. Invalid executables or paths reject the whole run up front.
#[allow(clippy::too_many_arguments)]
pub fn start_profile_run(
    app: Option<AppHandle>,
    db: Arc<Database>,
    manager: Arc<VerificationManager>,
    profile_id: &str,
    workspace: &Path,
    task_id: &str,
    session_id: &str,
    commit_sha: &str,
    checkpoint_id: &str,
) -> Result<VerificationRun, String> {
    let profile = get_profile(db.as_ref(), profile_id).ok_or_else(|| "Verification profile not found.".to_string())?;
    let root = validate_workspace(&workspace.to_string_lossy())?;
    let mut resolved = Vec::new();
    for spec in &profile.checks {
        let program = resolve_program(&spec.program)?;
        let cwd = resolve_cwd(&root, spec.cwd.as_deref())?;
        resolved.push((spec.clone(), program, cwd));
    }
    spawn_run(
        app,
        db,
        manager,
        &profile.project_id,
        &root,
        profile_id,
        &profile.name,
        task_id,
        session_id,
        commit_sha,
        checkpoint_id,
        resolved,
    )
}

/// Runs a single ad-hoc check (still explicit program + args, validated and confined).
#[allow(clippy::too_many_arguments)]
pub fn start_single_check(
    app: Option<AppHandle>,
    db: Arc<Database>,
    manager: Arc<VerificationManager>,
    project_id: &str,
    workspace: &Path,
    spec: CheckSpec,
    task_id: &str,
    session_id: &str,
) -> Result<VerificationRun, String> {
    let root = validate_workspace(&workspace.to_string_lossy())?;
    let program = resolve_program(&spec.program)?;
    let cwd = resolve_cwd(&root, spec.cwd.as_deref())?;
    let name = if spec.name.trim().is_empty() { spec.program.clone() } else { spec.name.clone() };
    spawn_run(app, db, manager, project_id, &root, "", &name, task_id, session_id, "", "", vec![(spec, program, cwd)])
}

/// Creates a new run containing only the checks that failed/timed out/cancelled in `run_id`.
pub fn rerun_failed(app: Option<AppHandle>, db: Arc<Database>, manager: Arc<VerificationManager>, run_id: &str, workspace: &Path) -> Result<VerificationRun, String> {
    let run = get_run(db.as_ref(), run_id).ok_or_else(|| "Verification run not found.".to_string())?;
    let failed: Vec<&VerificationCheck> = run
        .checks
        .iter()
        .filter(|c| matches!(c.status.as_str(), "failed" | "timed_out" | "cancelled"))
        .collect();
    if failed.is_empty() {
        return Err("This run has no failed checks to rerun.".into());
    }
    let root = validate_workspace(&workspace.to_string_lossy())?;
    let mut resolved = Vec::new();
    for c in failed {
        let program = resolve_program(&c.program)?;
        // saved cwd is a full path but resolve_cwd only takes relative ones
        let saved = Path::new(&c.cwd);
        let cwd = resolve_cwd(&root, saved.strip_prefix(&root).unwrap_or(saved).to_str())?;
        resolved.push((
            CheckSpec { id: c.check_id.clone(), name: c.name.clone(), program: c.program.clone(), args: c.args.clone(), cwd: None, timeout_ms: None },
            program,
            cwd,
        ));
    }
    spawn_run(
        app,
        db,
        manager,
        &run.project_id,
        &root,
        &run.profile_id,
        "rerun failed checks",
        &run.task_id,
        &run.session_id,
        &run.commit_sha,
        &run.checkpoint_id,
        resolved,
    )
}

pub fn cancel_run(app: Option<&AppHandle>, db: &Database, manager: &VerificationManager, run_id: &str) -> Result<(), String> {
    if !manager.cancel(run_id) {
        return Err("Verification run is not active.".into());
    }
    events::emit(app, db, "verification.cancelling", "", "", json!({"run_id": run_id}));
    Ok(())
}

/// Startup reconciliation: any run/check left running from a previous process is marked cancelled.
pub fn recover_on_startup(db: &Database) -> usize {
    let now = now_ms();
    let _ = db.query(|conn| {
        conn.execute("UPDATE verification_checks SET status = 'cancelled', cancelled = 1, ended = ? WHERE status IN ('queued', 'running')", params![now])?;
        Ok(())
    });
    db.query(|conn| {
        Ok(conn.execute("UPDATE verification_runs SET status = 'cancelled', ended = ? WHERE status IN ('queued', 'running')", params![now])?)
    })
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait_run(db: &Database, manager: &VerificationManager, run_id: &str) -> VerificationRun {
        for _ in 0..200 {
            if let Some(run) = get_run(db, run_id) {
                if run.status != "running" && run.status != "queued" && !manager.cancels.lock().unwrap().contains_key(run_id) {
                    return run;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        get_run(db, run_id).unwrap()
    }

    fn spec(program: &str, args: &[&str], timeout_ms: Option<u64>) -> CheckSpec {
        CheckSpec { id: "c1".into(), name: "check".into(), program: program.into(), args: args.iter().map(|s| s.to_string()).collect(), cwd: None, timeout_ms }
    }

    #[test]
    fn profile_run_reports_passing_and_failing_checks_independently() {
        let ws = std::env::temp_dir().join(format!("nivora-verify-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let db = Arc::new(Database::open_in_memory().unwrap());
        let manager = Arc::new(VerificationManager::default());
        let profile = save_profile(
            &db,
            None,
            "p1",
            "basic",
            "",
            &[
                CheckSpec { id: "ok".into(), name: "echo".into(), program: which::which("echo").unwrap().to_string_lossy().to_string(), args: vec!["hello".into()], cwd: None, timeout_ms: Some(5000) },
                CheckSpec { id: "bad".into(), name: "false".into(), program: which::which("false").unwrap().to_string_lossy().to_string(), args: vec![], cwd: None, timeout_ms: Some(5000) },
            ],
        )
        .unwrap();
        let run = start_profile_run(None, db.clone(), manager.clone(), &profile.id, &ws, "", "", "", "").unwrap();
        let done = wait_run(&db, &manager, &run.id);
        assert_eq!(done.status, "failed");
        let ok = done.checks.iter().find(|c| c.check_id == "ok").unwrap();
        let bad = done.checks.iter().find(|c| c.check_id == "bad").unwrap();
        assert_eq!(ok.status, "passed");
        assert!(ok.output.contains("hello"));
        assert_eq!(bad.status, "failed");
        assert_eq!(bad.exit_code, Some(1));
        let summary = summarize(&done);
        assert_eq!((summary.passed, summary.failed), (1, 1));
        let rerun = rerun_failed(None, db.clone(), manager.clone(), &run.id, &ws).unwrap();
        let rerun_done = wait_run(&db, &manager, &rerun.id);
        assert_eq!(rerun_done.checks.len(), 1);
        assert_eq!(rerun_done.checks[0].check_id, "bad");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn timeout_cancellation_output_limit_and_invalid_executable() {
        let ws = std::env::temp_dir().join(format!("nivora-verify-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let db = Arc::new(Database::open_in_memory().unwrap());
        let manager = Arc::new(VerificationManager::default());
        let sleep = which::which("sleep").unwrap().to_string_lossy().to_string();
        let timeout_run = start_single_check(None, db.clone(), manager.clone(), "p1", &ws, spec(&sleep, &["5"], Some(100)), "", "").unwrap();
        let done = wait_run(&db, &manager, &timeout_run.id);
        assert_eq!(done.status, "timed_out");
        assert!(done.checks[0].timed_out);

        let cancel_run_rec = start_single_check(None, db.clone(), manager.clone(), "p1", &ws, spec(&sleep, &["5"], Some(10_000)), "", "").unwrap();
        std::thread::sleep(Duration::from_millis(120));
        cancel_run(None, &db, &manager, &cancel_run_rec.id).unwrap();
        let done = wait_run(&db, &manager, &cancel_run_rec.id);
        assert_eq!(done.status, "cancelled");

        let sh = which::which("sh").unwrap().to_string_lossy().to_string();
        let noisy = start_single_check(
            None,
            db.clone(),
            manager.clone(),
            "p1",
            &ws,
            spec(&sh, &["-c", "head -c 400000 /dev/zero | tr '\\0' 'a'"], Some(10_000)),
            "",
            "",
        )
        .unwrap();
        let done = wait_run(&db, &manager, &noisy.id);
        assert_eq!(done.status, "passed");
        assert!(done.checks[0].output.contains("output truncated"));
        assert!(done.checks[0].output.len() < MAX_OUTPUT_CHARS + 100);

        let bad = start_single_check(None, db.clone(), manager.clone(), "p1", &ws, spec("/nonexistent/program", &[], None), "", "");
        assert!(bad.is_err());
        let bad_rel = start_single_check(None, db.clone(), manager.clone(), "p1", &ws, spec("./relative", &[], None), "", "");
        assert!(bad_rel.is_err());
        let escape = CheckSpec { cwd: Some("../".into()), ..spec(&sleep, &["0"], Some(1000)) };
        assert!(start_single_check(None, db, manager, "p1", &ws, escape, "", "").is_err());
        let _ = std::fs::remove_dir_all(&ws);
    }
}
