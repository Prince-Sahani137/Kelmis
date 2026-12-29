use crate::audit;
use crate::db::Database;
use crate::events;
use crate::security::{now_ms, redact_secrets, resolve_in_workspace, validate_workspace};
use rusqlite::params;
use std::sync::Arc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use tauri::AppHandle;
use walkdir::WalkDir;

const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 500 * 1024 * 1024;

/// Root checkpoint manager, holds DB reference and data dir path.
#[derive(Clone)]
pub struct CheckpointsRoot {
    db: Arc<Database>,
    data_dir: PathBuf,
}

impl CheckpointsRoot {
    pub fn new(db: &Arc<Database>, data_dir: PathBuf) -> Result<Self, String> {
        Ok(Self { db: db.clone(), data_dir })
    }
}
const EXCLUDED_DIRS: &[&str] = &[
    ".git", "node_modules", "target", "dist", "build", "out", ".next", ".nuxt", ".venv", "venv",
    "__pycache__", ".cache", ".gradle", ".idea", "coverage", "vendor", ".svelte-kit", ".dart_tool",
];
const SENSITIVE_NAMES: &[&str] = &[".env", ".npmrc", ".netrc", "credentials", "id_rsa", "id_ed25519", "id_dsa", "id_ecdsa"];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Checkpoint {
    pub id: String,
    pub project_id: String,
    pub description: String,
    pub tags: Vec<String>,
    pub created: i64,
    pub git_commit: String,
    pub git_branch: String,
    pub sessions: Vec<String>,
    pub file_summary: serde_json::Value,
    pub snapshot_bytes: i64,
    pub reason: String,
    pub excluded: Vec<String>,
    pub manifest_hash: String,
    pub file_count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FileEntry {
    pub relative: String,
    pub hash: String,
    pub size: i64,
    pub mode: i64,
    pub mtime: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DiffEntry {
    pub relative: String,
    pub kind: String,
    pub checkpoint_hash: String,
    pub current_hash: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CheckpointDiff {
    pub checkpoint_id: String,
    pub other_checkpoint_id: Option<String>,
    pub workspace: Option<String>,
    pub added: Vec<DiffEntry>,
    pub removed: Vec<DiffEntry>,
    pub modified: Vec<DiffEntry>,
    pub unchanged: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FileOp {
    pub relative: String,
    pub hash: String,
    pub old_hash: String,
    pub size: i64,
    pub mode: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RestorePlan {
    pub id: String,
    pub checkpoint_id: String,
    pub workspace: String,
    pub created: i64,
    pub plan_hash: String,
    pub workspace_fingerprint: String,
    pub creates: Vec<FileOp>,
    pub replaces: Vec<FileOp>,
    pub deletes: Vec<String>,
    pub excluded: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RestoreResult {
    pub checkpoint_id: String,
    pub plan_hash: String,
    pub created: usize,
    pub replaced: usize,
    pub deleted: usize,
    pub backup_checkpoint_id: String,
}

pub fn base_dir() -> Result<PathBuf, String> {
    let base = std::env::var("NIVORA_DATA_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::data_dir().map(|d| d.join("nivora")))
        .unwrap_or_else(|| PathBuf::from(".nivora"));
    let dir = base.join("checkpoints");
    fs::create_dir_all(dir.join("objects")).map_err(|e| format!("Could not create checkpoint folder: {e}"))?;
    fs::create_dir_all(dir.join("tmp")).map_err(|e| format!("Could not create checkpoint temp folder: {e}"))?;
    dir.canonicalize().map_err(|e| format!("Could not resolve checkpoint folder: {e}"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn is_sensitive(name: &str) -> bool {
    let lower = name.to_lowercase();
    if SENSITIVE_NAMES.contains(&lower.as_str()) {
        return true;
    }
    lower.starts_with(".env")
        || lower.ends_with(".pem")
        || lower.ends_with(".key")
        || lower.ends_with(".p12")
        || lower.ends_with(".pfx")
        || lower.starts_with("id_rsa")
        || lower.starts_with("id_ed25519")
        || lower.starts_with("credentials")
}

fn object_path(base: &Path, hash: &str) -> PathBuf {
    base.join("objects").join(&hash[..2]).join(hash)
}

fn write_object(base: &Path, hash: &str, data: &[u8]) -> Result<(), String> {
    let path = object_path(base, hash);
    if path.exists() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Could not create object folder: {e}"))?;
    }
    let tmp = base.join("tmp").join(format!("{}-{}", hash, uuid::Uuid::new_v4()));
    fs::write(&tmp, data).map_err(|e| format!("Could not write checkpoint object: {e}"))?;
    fs::rename(&tmp, &path).map_err(|e| format!("Could not store checkpoint object: {e}"))
}

fn read_object(base: &Path, hash: &str) -> Result<Vec<u8>, String> {
    let path = object_path(base, hash);
    let mut file = fs::File::open(&path).map_err(|e| format!("Checkpoint object {hash} is missing: {e}"))?;
    let mut data = Vec::new();
    file.read_to_end(&mut data).map_err(|e| format!("Could not read checkpoint object: {e}"))?;
    if sha256_hex(&data) != hash {
        return Err(format!("Checkpoint object {hash} is corrupted (hash mismatch)."));
    }
    Ok(data)
}

struct ScanResult {
    entries: Vec<FileEntry>,
    excluded: Vec<String>,
    total_bytes: u64,
}

/// Walks the workspace without following symlinks, skipping generated dirs and credential-looking files.
fn scan_workspace(root: &Path, store: Option<&Path>) -> Result<ScanResult, String> {
    let mut entries = Vec::new();
    let mut excluded = Vec::new();
    let mut total_bytes: u64 = 0;
    let mut walker = WalkDir::new(root).follow_links(false).into_iter();
    // manual loop so skipped folders still get listed, no ghosting
    while let Some(item) = walker.next() {
        let Ok(entry) = item else { continue };
        if entry.depth() == 0 {
            continue;
        }
        let path = entry.path();
        let rel = path.strip_prefix(root).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
        let name = entry.file_name().to_string_lossy().to_string();
        if entry.file_type().is_symlink() {
            excluded.push(format!("{rel} (symlink)"));
            continue;
        }
        if entry.file_type().is_dir() {
            if EXCLUDED_DIRS.contains(&name.as_str()) {
                excluded.push(format!("{rel}/ (excluded directory)"));
                walker.skip_current_dir();
            }
            continue;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        if EXCLUDED_DIRS.contains(&name.as_str()) {
            excluded.push(format!("{rel} (excluded directory)"));
            continue;
        }
        if is_sensitive(&name) {
            excluded.push(format!("{rel} (sensitive filename)"));
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if meta.len() > MAX_FILE_BYTES {
            excluded.push(format!("{rel} (larger than {} MiB)", MAX_FILE_BYTES / 1024 / 1024));
            continue;
        }
        if total_bytes + meta.len() > MAX_TOTAL_BYTES {
            excluded.push(format!("{rel} (checkpoint size limit reached)"));
            continue;
        }
        let Ok(data) = fs::read(path) else {
            excluded.push(format!("{rel} (unreadable)"));
            continue;
        };
        let hash = sha256_hex(&data);
        if let Some(base) = store {
            write_object(base, &hash, &data)?;
        }
        total_bytes += data.len() as u64;
        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode() as i64 & 0o777
        };
        #[cfg(not(unix))]
        let mode = 0o644i64;
        let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
        entries.push(FileEntry { relative: rel, hash, size: data.len() as i64, mode, mtime });
    }
    entries.sort_by(|a, b| a.relative.cmp(&b.relative));
    Ok(ScanResult { entries, excluded, total_bytes })
}

fn row_to_checkpoint(r: &rusqlite::Row<'_>) -> rusqlite::Result<Checkpoint> {
    let tags: String = r.get(3)?;
    let sessions: String = r.get(7)?;
    let summary: String = r.get(8)?;
    let excluded: String = r.get(11)?;
    Ok(Checkpoint {
        id: r.get(0)?,
        project_id: r.get(1)?,
        description: r.get(2)?,
        tags: serde_json::from_str(&tags).unwrap_or_default(),
        created: r.get(4)?,
        git_commit: r.get(5)?,
        git_branch: r.get(6)?,
        sessions: serde_json::from_str(&sessions).unwrap_or_default(),
        file_summary: serde_json::from_str(&summary).unwrap_or(json!({})),
        snapshot_bytes: r.get(9)?,
        reason: r.get(10)?,
        excluded: serde_json::from_str(&excluded).unwrap_or_default(),
        manifest_hash: r.get(12)?,
        file_count: r.get(13)?,
    })
}

const CKPT_COLS: &str = "id, project_id, description, tags_json, created, git_commit, git_branch, sessions_json, file_summary_json, snapshot_bytes, reason, excluded_json, manifest_hash, file_count";

pub fn list_checkpoints(db: &Database, project_id: Option<&str>) -> Vec<Checkpoint> {
    db.query(|conn| {
        let (sql, args): (String, Vec<String>) = match project_id.filter(|s| !s.trim().is_empty()) {
            Some(p) => (format!("SELECT {CKPT_COLS} FROM checkpoints WHERE project_id = ? ORDER BY created DESC"), vec![p.to_string()]),
            None => (format!("SELECT {CKPT_COLS} FROM checkpoints ORDER BY created DESC"), vec![]),
        };
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), row_to_checkpoint)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

pub fn get_checkpoint(db: &Database, id: &str) -> Option<Checkpoint> {
    use rusqlite::OptionalExtension;
    db.query(|conn| conn.query_row(&format!("SELECT {CKPT_COLS} FROM checkpoints WHERE id = ?"), params![id], row_to_checkpoint).optional())
        .ok()
        .flatten()
}

pub fn checkpoint_files(db: &Database, id: &str) -> Vec<FileEntry> {
    db.query(|conn| {
        let mut stmt = conn.prepare("SELECT relative, hash, size, mode, mtime FROM checkpoint_files WHERE checkpoint_id = ? ORDER BY relative")?;
        let rows = stmt.query_map(params![id], |r| {
            Ok(FileEntry { relative: r.get(0)?, hash: r.get(1)?, size: r.get(2)?, mode: r.get(3)?, mtime: r.get(4)? })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

fn git_meta(root: &Path) -> (String, String) {
    let run = |args: &[&str]| -> String {
        std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    };
    (run(&["rev-parse", "HEAD"]), run(&["rev-parse", "--abbrev-ref", "HEAD"]))
}

#[allow(clippy::too_many_arguments)]
pub fn create_checkpoint_in(
    app: Option<&AppHandle>,
    db: &Database,
    base: &Path,
    project_id: &str,
    workspace: &Path,
    description: &str,
    tags: &[String],
    reason: &str,
) -> Result<Checkpoint, String> {
    let root = validate_workspace(&workspace.to_string_lossy())?;
    let scan = scan_workspace(&root, Some(base))?;
    let manifest_hash = sha256_hex(serde_json::to_string(&scan.entries).unwrap_or_default().as_bytes());
    let (git_commit, git_branch) = git_meta(&root);
    let sessions: Vec<String> = db
        .query(|conn| {
            let mut stmt = conn.prepare("SELECT id FROM agent_sessions WHERE project_id = ? AND state IN ('starting', 'running')")?;
            let rows = stmt.query_map(params![project_id], |r| r.get::<_, String>(0))?;
            Ok(rows.filter_map(|r| r.ok()).collect())
        })
        .unwrap_or_default();
    let mut ext_counts = serde_json::Map::new();
    for e in &scan.entries {
        let ext = Path::new(&e.relative).extension().and_then(|s| s.to_str()).unwrap_or("(none)").to_lowercase();
        let count = ext_counts.get(&ext).and_then(|v| v.as_u64()).unwrap_or(0) + 1;
        ext_counts.insert(ext, json!(count));
    }
    let summary = json!({"files": scan.entries.len(), "bytes": scan.total_bytes, "by_extension": ext_counts});
    let id = uuid::Uuid::new_v4().to_string();
    let now = now_ms();
    let tags_json = serde_json::to_string(tags).unwrap_or_else(|_| "[]".into());
    let sessions_json = serde_json::to_string(&sessions).unwrap_or_else(|_| "[]".into());
    let excluded_json = serde_json::to_string(&scan.excluded).unwrap_or_else(|_| "[]".into());
    let clean_desc: String = redact_secrets(description).chars().take(500).collect();
    db.tx(|tx| {
        tx.execute(
            "INSERT INTO checkpoints(id, project_id, description, tags_json, created, git_commit, git_branch, sessions_json, file_summary_json, snapshot_bytes, reason, excluded_json, manifest_hash, file_count)
             VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                id,
                project_id.trim(),
                clean_desc,
                tags_json,
                now,
                git_commit,
                git_branch,
                sessions_json,
                summary.to_string(),
                scan.total_bytes as i64,
                reason,
                excluded_json,
                manifest_hash,
                scan.entries.len() as i64
            ],
        )?;
        for e in &scan.entries {
            tx.execute(
                "INSERT INTO checkpoint_files(checkpoint_id, relative, hash, size, mode, mtime) VALUES(?, ?, ?, ?, ?, ?)",
                params![id, e.relative, e.hash, e.size, e.mode, e.mtime],
            )?;
        }
        Ok(())
    })?;
    audit::record(db, "user", "checkpoint.created", &id, &root.to_string_lossy(), "ok", reason);
    events::emit(app, db, "checkpoint.created", project_id, "", json!({"checkpoint_id": id, "reason": reason, "files": scan.entries.len()}));
    get_checkpoint(db, &id).ok_or_else(|| "Checkpoint was not saved.".into())
}

pub fn create_checkpoint(
    app: Option<&AppHandle>,
    db: &Database,
    project_id: &str,
    workspace: &Path,
    description: &str,
    tags: &[String],
    reason: &str,
) -> Result<Checkpoint, String> {
    let base = base_dir()?;
    create_checkpoint_in(app, db, &base, project_id, workspace, description, tags, reason)
}

pub fn update_checkpoint_meta(db: &Database, id: &str, description: Option<&str>, tags: Option<&[String]>) -> Result<Checkpoint, String> {
    let ck = get_checkpoint(db, id).ok_or_else(|| "Checkpoint not found.".to_string())?;
    let desc = description.map(|d| redact_secrets(d).chars().take(500).collect::<String>()).unwrap_or(ck.description);
    let tags_json = serde_json::to_string(&tags.map(|t| t.to_vec()).unwrap_or(ck.tags)).unwrap_or_else(|_| "[]".into());
    db.query(|conn| {
        conn.execute("UPDATE checkpoints SET description = ?, tags_json = ? WHERE id = ?", params![desc, tags_json, id])?;
        Ok(())
    })?;
    get_checkpoint(db, id).ok_or_else(|| "Checkpoint not found.".into())
}

fn diff_entries(a: &[FileEntry], b: &[FileEntry]) -> (Vec<DiffEntry>, Vec<DiffEntry>, Vec<DiffEntry>, usize) {
    use std::collections::HashMap;
    let map_a: HashMap<&str, &FileEntry> = a.iter().map(|e| (e.relative.as_str(), e)).collect();
    let map_b: HashMap<&str, &FileEntry> = b.iter().map(|e| (e.relative.as_str(), e)).collect();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut modified = Vec::new();
    let mut unchanged = 0;
    for (rel, eb) in &map_b {
        match map_a.get(rel) {
            None => added.push(DiffEntry { relative: rel.to_string(), kind: "added".into(), checkpoint_hash: String::new(), current_hash: eb.hash.clone() }),
            Some(ea) if ea.hash != eb.hash => modified.push(DiffEntry {
                relative: rel.to_string(),
                kind: "modified".into(),
                checkpoint_hash: ea.hash.clone(),
                current_hash: eb.hash.clone(),
            }),
            Some(_) => unchanged += 1,
        }
    }
    for (rel, ea) in &map_a {
        if !map_b.contains_key(rel) {
            removed.push(DiffEntry { relative: rel.to_string(), kind: "removed".into(), checkpoint_hash: ea.hash.clone(), current_hash: String::new() });
        }
    }
    added.sort_by(|x, y| x.relative.cmp(&y.relative));
    removed.sort_by(|x, y| x.relative.cmp(&y.relative));
    modified.sort_by(|x, y| x.relative.cmp(&y.relative));
    (added, removed, modified, unchanged)
}

pub fn compare_with_workspace(db: &Database, checkpoint_id: &str, workspace: &Path) -> Result<CheckpointDiff, String> {
    let ck = get_checkpoint(db, checkpoint_id).ok_or_else(|| "Checkpoint not found.".to_string())?;
    let root = validate_workspace(&workspace.to_string_lossy())?;
    let current = scan_workspace(&root, None)?;
    let old = checkpoint_files(db, checkpoint_id);
    let (added, removed, modified, unchanged) = diff_entries(&old, &current.entries);
    Ok(CheckpointDiff {
        checkpoint_id: checkpoint_id.to_string(),
        other_checkpoint_id: None,
        workspace: Some(root.to_string_lossy().to_string()),
        added,
        removed,
        modified,
        unchanged: unchanged + 0 * ck.file_count as usize,
    })
}

pub fn compare_checkpoints(db: &Database, a: &str, b: &str) -> Result<CheckpointDiff, String> {
    if get_checkpoint(db, a).is_none() || get_checkpoint(db, b).is_none() {
        return Err("Checkpoint not found.".into());
    }
    let old = checkpoint_files(db, a);
    let new = checkpoint_files(db, b);
    let (added, removed, modified, unchanged) = diff_entries(&old, &new);
    Ok(CheckpointDiff { checkpoint_id: a.to_string(), other_checkpoint_id: Some(b.to_string()), workspace: None, added, removed, modified, unchanged })
}

fn workspace_fingerprint(root: &Path) -> Result<String, String> {
    let scan = scan_workspace(root, None)?;
    Ok(sha256_hex(serde_json::to_string(&scan.entries).unwrap_or_default().as_bytes()))
}

fn plan_hash(checkpoint_id: &str, workspace: &str, creates: &[FileOp], replaces: &[FileOp], deletes: &[String], fingerprint: &str) -> String {
    let canonical = json!({
        "checkpoint_id": checkpoint_id,
        "workspace": workspace,
        "creates": creates,
        "replaces": replaces,
        "deletes": deletes,
        "fingerprint": fingerprint,
    });
    sha256_hex(canonical.to_string().as_bytes())
}

/// Two-step restore, step 1: compute exactly what would change, without touching the workspace.
pub fn plan_restore(db: &Database, checkpoint_id: &str, workspace: &Path) -> Result<RestorePlan, String> {
    let ck = get_checkpoint(db, checkpoint_id).ok_or_else(|| "Checkpoint not found.".to_string())?;
    let root = validate_workspace(&workspace.to_string_lossy())?;
    let current = scan_workspace(&root, None)?;
    let manifest = checkpoint_files(db, checkpoint_id);
    let current_map: std::collections::HashMap<&str, &FileEntry> = current.entries.iter().map(|e| (e.relative.as_str(), e)).collect();
    let manifest_map: std::collections::HashMap<&str, &FileEntry> = manifest.iter().map(|e| (e.relative.as_str(), e)).collect();
    let mut creates = Vec::new();
    let mut replaces = Vec::new();
    let mut deletes = Vec::new();
    for e in &manifest {
        let op = FileOp { relative: e.relative.clone(), hash: e.hash.clone(), old_hash: String::new(), size: e.size, mode: e.mode };
        match current_map.get(e.relative.as_str()) {
            None => creates.push(op),
            Some(cur) if cur.hash != e.hash => replaces.push(FileOp { old_hash: cur.hash.clone(), ..op }),
            Some(_) => {}
        }
    }
    for e in &current.entries {
        if !manifest_map.contains_key(e.relative.as_str()) {
            deletes.push(e.relative.clone());
        }
    }
    let fp = sha256_hex(serde_json::to_string(&current.entries).unwrap_or_default().as_bytes());
    let ph = plan_hash(checkpoint_id, &root.to_string_lossy(), &creates, &replaces, &deletes, &fp);
    let mut warnings = vec![
        "Restoring files does not undo external side effects (API calls, database migrations, sent messages).".to_string(),
    ];
    if !current.excluded.is_empty() {
        warnings.push(format!("{} excluded/sensitive files will be left untouched.", current.excluded.len()));
    }
    Ok(RestorePlan {
        id: uuid::Uuid::new_v4().to_string(),
        checkpoint_id: checkpoint_id.to_string(),
        workspace: root.to_string_lossy().to_string(),
        created: now_ms(),
        plan_hash: ph,
        workspace_fingerprint: fp,
        creates,
        replaces,
        deletes,
        excluded: current.excluded,
        warnings,
    })
    .map(|p| {
        let _ = ck;
        p
    })
}

/// Two-step restore, step 2: recompute the plan, require matching hash + confirmed flag, back up, then apply.
pub fn apply_restore(
    app: Option<&AppHandle>,
    db: &Database,
    base: &Path,
    project_id: &str,
    checkpoint_id: &str,
    workspace: &Path,
    expected_plan_hash: &str,
    confirmed: bool,
) -> Result<RestoreResult, String> {
    if !confirmed {
        return Err("Restore must be explicitly confirmed after reviewing the plan.".into());
    }
    let plan = plan_restore(db, checkpoint_id, workspace)?;
    if plan.plan_hash != expected_plan_hash {
        return Err("Restore plan is stale: the workspace changed since it was reviewed. Generate a new plan.".into());
    }
    let root = validate_workspace(&workspace.to_string_lossy())?;
    let backup = create_checkpoint_in(app, db, base, project_id, &root, &format!("Automatic backup before restoring {checkpoint_id}"), &["auto".into()], "pre_restore")?;
    let mut created = 0;
    let mut replaced = 0;
    for (ops, is_replace) in [(&plan.creates, false), (&plan.replaces, true)] {
        for op in ops {
            let data = read_object(base, &op.hash)?;
            let target = resolve_in_workspace(&root, &op.relative)?;
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("Could not create folder for {}: {e}", op.relative))?;
            }
            // Re-check confinement after creating parent dirs (defends against symlink swaps).
            let parent_canon = target.parent().and_then(|p| p.canonicalize().ok()).ok_or_else(|| "Could not resolve target folder.".to_string())?;
            if !parent_canon.starts_with(&root) {
                return Err("Restore target escapes the workspace.".into());
            }
            let tmp = parent_canon.join(format!(".nivora-restore-{}", uuid::Uuid::new_v4()));
            fs::write(&tmp, &data).map_err(|e| format!("Could not write restored file: {e}"))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode((op.mode as u32) & 0o777));
            }
            fs::rename(&tmp, &target).map_err(|e| format!("Could not replace {}: {e}", op.relative))?;
            if is_replace {
                replaced += 1;
            } else {
                created += 1;
            }
        }
    }
    let mut deleted = 0;
    for rel in &plan.deletes {
        let target = resolve_in_workspace(&root, rel)?;
        if target.is_file() {
            fs::remove_file(&target).map_err(|e| format!("Could not delete {rel}: {e}"))?;
            deleted += 1;
        }
    }
    audit::record(db, "user", "checkpoint.restored", checkpoint_id, &root.to_string_lossy(), "ok", &format!("created={created} replaced={replaced} deleted={deleted}"));
    events::emit(
        app,
        db,
        "checkpoint.restored",
        project_id,
        "",
        json!({"checkpoint_id": checkpoint_id, "backup_checkpoint_id": backup.id, "created": created, "replaced": replaced, "deleted": deleted}),
    );
    Ok(RestoreResult {
        checkpoint_id: checkpoint_id.to_string(),
        plan_hash: plan.plan_hash,
        created,
        replaced,
        deleted,
        backup_checkpoint_id: backup.id,
    })
}

/// Deletes checkpoint metadata and garbage-collects content-addressed objects no longer referenced.
pub fn delete_checkpoint(db: &Database, base: &Path, id: &str) -> Result<(), String> {
    let ck = get_checkpoint(db, id).ok_or_else(|| "Checkpoint not found.".to_string())?;
    let referenced: HashSet<String> = db
        .query(|conn| {
            let mut stmt = conn.prepare("SELECT DISTINCT hash FROM checkpoint_files WHERE checkpoint_id != ?")?;
            let rows = stmt.query_map(params![id], |r| r.get::<_, String>(0))?;
            Ok(rows.filter_map(|r| r.ok()).collect())
        })
        .unwrap_or_default();
    let files = checkpoint_files(db, id);
    db.query(|conn| {
        conn.execute("DELETE FROM checkpoints WHERE id = ?", params![id])?;
        Ok(())
    })?;
    for e in files {
        if !referenced.contains(&e.hash) {
            let _ = fs::remove_file(object_path(base, &e.hash));
        }
    }
    audit::record(db, "user", "checkpoint.deleted", id, "", "ok", &ck.reason);
    Ok(())
}

/// Clears leftover temp files from interrupted snapshot/restore operations.
pub fn cleanup_incomplete(base: &Path) -> usize {
    let tmp = base.join("tmp");
    let mut removed = 0;
    if let Ok(entries) = fs::read_dir(&tmp) {
        for entry in entries.flatten() {
            if entry.path().is_file() && fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nivora-ckpt-ws-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::create_dir_all(dir.join("node_modules/pkg")).unwrap();
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::write(dir.join("src/main.rs"), "fn main() { println!(\"v1\"); }\n").unwrap();
        fs::write(dir.join("README.md"), "readme\n").unwrap();
        fs::write(dir.join(".env"), "SECRET=supersecret\n").unwrap();
        fs::write(dir.join("node_modules/pkg/index.js"), "junk\n").unwrap();
        fs::write(dir.join(".git/config"), "gitstuff\n").unwrap();
        dir
    }

    fn base() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nivora-ckpt-base-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("objects")).unwrap();
        fs::create_dir_all(dir.join("tmp")).unwrap();
        dir
    }

    #[test]
    fn checkpoint_excludes_sensitive_and_generated_files_and_dedups_objects() {
        let ws = workspace();
        let base = base();
        let db = Database::open_in_memory().unwrap();
        let ck = create_checkpoint_in(None, &db, &base, "p1", &ws, "first", &["v1".into()], "manual").unwrap();
        assert_eq!(ck.file_count, 2);
        assert!(ck.excluded.iter().any(|e| e.contains(".env")));
        assert!(ck.excluded.iter().any(|e| e.contains("node_modules")));
        assert!(ck.excluded.iter().any(|e| e.contains(".git")));
        let files = checkpoint_files(&db, &ck.id);
        assert!(files.iter().all(|f| f.relative != ".env" && !f.relative.contains("node_modules")));
        let objects_after_first = count_objects(&base);
        assert_eq!(objects_after_first, 2);
        let ck2 = create_checkpoint_in(None, &db, &base, "p1", &ws, "second", &[], "manual").unwrap();
        assert_eq!(count_objects(&base), objects_after_first, "unchanged files should be deduplicated");
        assert_eq!(ck2.manifest_hash, ck.manifest_hash);
        let _ = fs::remove_dir_all(&ws);
        let _ = fs::remove_dir_all(&base);
    }

    fn count_objects(base: &Path) -> usize {
        WalkDir::new(base.join("objects")).into_iter().filter_map(|e| e.ok()).filter(|e| e.file_type().is_file()).count()
    }

    #[test]
    fn restore_plan_detects_stale_workspace_and_restores_files() {
        let ws = workspace();
        let base = base();
        let db = Database::open_in_memory().unwrap();
        let ck = create_checkpoint_in(None, &db, &base, "p1", &ws, "before edits", &[], "manual").unwrap();
        fs::write(ws.join("src/main.rs"), "fn main() { println!(\"v2\"); }\n").unwrap();
        fs::write(ws.join("new.txt"), "new\n").unwrap();
        fs::remove_file(ws.join("README.md")).unwrap();

        let diff = compare_with_workspace(&db, &ck.id, &ws).unwrap();
        assert_eq!(diff.modified.len(), 1);
        assert_eq!(diff.added.len(), 1);
        assert_eq!(diff.removed.len(), 1);

        let plan = plan_restore(&db, &ck.id, &ws).unwrap();
        assert_eq!(plan.creates.len(), 1);
        assert_eq!(plan.replaces.len(), 1);
        assert_eq!(plan.deletes, vec!["new.txt".to_string()]);
        assert!(plan.excluded.iter().any(|e| e.contains(".env")));

        // Change workspace after planning -> stale plan must be rejected.
        fs::write(ws.join("extra.txt"), "changed\n").unwrap();
        assert!(apply_restore(None, &db, &base, "p1", &ck.id, &ws, &plan.plan_hash, true).unwrap_err().contains("stale"));

        let fresh = plan_restore(&db, &ck.id, &ws).unwrap();
        assert!(apply_restore(None, &db, &base, "p1", &ck.id, &ws, &fresh.plan_hash, false).is_err());
        let result = apply_restore(None, &db, &base, "p1", &ck.id, &ws, &fresh.plan_hash, true).unwrap();
        assert_eq!(result.replaced, 1);
        assert_eq!(result.created, 1);
        assert_eq!(result.deleted, 2);
        assert_eq!(fs::read_to_string(ws.join("src/main.rs")).unwrap(), "fn main() { println!(\"v1\"); }\n");
        assert!(ws.join("README.md").exists());
        assert!(!ws.join("new.txt").exists());
        assert!(!ws.join("extra.txt").exists());
        // Excluded files untouched.
        assert!(ws.join(".env").exists());
        assert!(ws.join("node_modules/pkg/index.js").exists());
        // Backup checkpoint was created before restoring.
        assert!(get_checkpoint(&db, &result.backup_checkpoint_id).is_some());
        let _ = fs::remove_dir_all(&ws);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn deleting_checkpoint_garbage_collects_unreferenced_objects() {
        let ws = workspace();
        let base = base();
        let db = Database::open_in_memory().unwrap();
        let ck = create_checkpoint_in(None, &db, &base, "p1", &ws, "a", &[], "manual").unwrap();
        assert_eq!(count_objects(&base), 2);
        delete_checkpoint(&db, &base, &ck.id).unwrap();
        assert_eq!(count_objects(&base), 0);
        let _ = fs::remove_dir_all(&ws);
        let _ = fs::remove_dir_all(&base);
    }
}
