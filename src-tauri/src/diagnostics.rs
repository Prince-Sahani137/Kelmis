//! Environment diagnostics / onboarding support: every check is a real probe of this machine.
use crate::agents;
use crate::db::Database;
use crate::security::now_ms;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiagnosticCheck {
    pub id: String,
    pub label: String,
    pub status: String, // "ok" | "warn" | "fail"
    pub detail: String,
    pub fix: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiagnosticsReport {
    pub generated_at: i64,
    pub os: String,
    pub ok: usize,
    pub warnings: usize,
    pub failures: usize,
    pub checks: Vec<DiagnosticCheck>,
}

fn check(id: &str, label: &str, status: &str, detail: impl Into<String>, fix: impl Into<String>) -> DiagnosticCheck {
    DiagnosticCheck { id: id.into(), label: label.into(), status: status.into(), detail: detail.into(), fix: fix.into() }
}

fn command_version(program: &str) -> Option<String> {
    let out = std::process::Command::new(program).arg("--version").stdin(std::process::Stdio::null()).output().ok()?;
    if !out.status.success() && out.stdout.is_empty() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    if line.is_empty() { None } else { Some(line.chars().take(120).collect()) }
}

fn os_name() -> String {
    std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|raw| {
            raw.lines().find_map(|line| line.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string()))
        })
        .unwrap_or_else(|| std::env::consts::OS.to_string())
}

pub fn run(db: &Database, overrides: &HashMap<String, String>) -> DiagnosticsReport {
    let mut checks: Vec<DiagnosticCheck> = Vec::new();

    // OS + architecture
    checks.push(check("os", "Operating system", "ok", format!("{} ({})", os_name(), std::env::consts::ARCH), ""));

    // Data folder + database
    let db_path = db
        .query(|conn| conn.query_row("PRAGMA database_list", [], |r| r.get::<_, String>(2)))
        .unwrap_or_default();
    if db_path.is_empty() {
        checks.push(check("database", "Local database", "ok", "In-memory database (test mode).", ""));
    } else {
        let exists = std::path::Path::new(&db_path).exists();
        checks.push(check("database", "Local database", if exists { "ok" } else { "fail" }, format!("SQLite at {db_path} (schema v{})", db.schema_version()), "Check folder permissions under your data directory."));
    }

    // Keyring readiness
    let dbus = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().filter(|s| !s.trim().is_empty());
    let has_secret_tool = which::which("secret-tool").is_ok();
    if dbus.is_some() && has_secret_tool {
        checks.push(check("keyring", "Secret Service (API-key storage)", "ok", "D-Bus session and secret-tool are available.", ""));
    } else if dbus.is_some() {
        checks.push(check("keyring", "Secret Service (API-key storage)", "warn", "D-Bus session is present, but libsecret tools were not found. The app uses the Secret Service D-Bus API directly; install libsecret for diagnostics only.", "Install libsecret (e.g. `sudo apt install libsecret-tools`)."));
    } else {
        checks.push(check("keyring", "Secret Service (API-key storage)", "fail", "No D-Bus session bus was detected. Keys cannot be stored in the keyring from a headless shell.", "Run Kelmis inside a desktop session, or start one with `dbus-run-session`."));
    }

    // Shell + git
    let shell = std::env::var("SHELL").ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "/bin/sh".into());
    if std::path::Path::new(&shell).exists() || which::which(&shell).is_ok() {
        checks.push(check("shell", "Shell", "ok", shell, ""));
    } else {
        checks.push(check("shell", "Shell", "warn", format!("$SHELL is set to {shell}, which was not found. Falling back to /bin/sh."), "Install bash/zsh or fix $SHELL."));
    }
    match command_version("git") {
        Some(v) => checks.push(check("git", "Git", "ok", v, "")),
        None => checks.push(check("git", "Git", "fail", "Git was not found on PATH. Git history, worktrees and diffs will not work.", "Install git with your package manager.")),
    }

    // Coding runtime CLIs
    for h in agents::detect_harnesses(overrides) {
        if h.found {
            let detail = if h.version.is_empty() { h.path.clone() } else { format!("{} ({})", h.version, h.path) };
            checks.push(check(&format!("runtime-{}", h.id), &h.label, "ok", detail, ""));
        } else {
            checks.push(check(
                &format!("runtime-{}", h.id),
                &h.label,
                "warn",
                format!("{} was not found on PATH.", h.executable),
                format!("Install {} or set its executable path in Agents.", h.label),
            ));
        }
    }

    // Supporting tooling
    for (id, label, binary, required, fix) in [
        ("node", "Node.js", "node", false, "Install Node.js 20+ (needed for many MCP servers)."),
        ("npm", "npm", "npm", false, "Install npm alongside Node.js."),
        ("bun", "Bun", "bun", false, "Optional: install Bun for faster JS tooling."),
        ("cargo", "Rust / Cargo", "cargo", false, "Install Rust via rustup to build Rust projects."),
        ("python", "Python", "python3", false, "Install python3 for Python projects and scripts."),
    ] {
        match command_version(binary) {
            Some(v) => checks.push(check(id, label, "ok", v, "")),
            None => checks.push(check(id, label, if required { "fail" } else { "warn" }, format!("{binary} not found on PATH."), fix)),
        }
    }

    // Music backends
    let music = ["mpv", "ffplay"].into_iter().find(|b| which::which(b).is_ok());
    match music {
        Some(b) => checks.push(check("music", "Music playback", "ok", format!("Using {b}."), "")),
        None => checks.push(check("music", "Music playback", "warn", "Neither mpv nor ffplay was found; the music player will stay disabled.", "Install mpv or ffmpeg (ffplay).")),
    }

    // Workspace + MCP state
    let projects = db.list_projects();
    if projects.is_empty() {
        checks.push(check("workspace", "Workspace", "warn", "No project folder has been added yet.", "Add a project from the workspace picker."));
    } else {
        let bad: Vec<String> = projects
            .iter()
            .filter(|p| !std::path::Path::new(&p.path).is_dir())
            .map(|p| p.name.clone())
            .collect();
        if bad.is_empty() {
            checks.push(check("workspace", "Workspace", "ok", format!("{} project(s) registered.", projects.len()), ""));
        } else {
            checks.push(check("workspace", "Workspace", "warn", format!("Missing folders: {}", bad.join(", ")), "Re-add or remove the missing projects in Settings."));
        }
    }
    let servers = db.list_mcp_servers();
    let connected = servers.iter().filter(|s| s.status == "connected").count();
    let failing = servers.iter().filter(|s| s.status.starts_with("error")).count();
    if failing > 0 {
        checks.push(check("mcp", "MCP servers", "warn", format!("{connected} connected, {failing} failing out of {}.", servers.len()), "Reconnect failing servers from the MCP page or check their tokens."));
    } else {
        checks.push(check("mcp", "MCP servers", "ok", format!("{connected} connected of {} configured.", servers.len()), ""));
    }

    // Agents can only run inside a registered workspace
    let ok = checks.iter().filter(|c| c.status == "ok").count();
    let warnings = checks.iter().filter(|c| c.status == "warn").count();
    let failures = checks.iter().filter(|c| c.status == "fail").count();
    DiagnosticsReport { generated_at: now_ms(), os: os_name(), ok, warnings, failures, checks }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_probe_returns_real_checks() {
        let db = Database::open_in_memory().unwrap();
        let report = run(&db, &HashMap::new());
        assert!(!report.checks.is_empty());
        assert!(report.checks.iter().any(|c| c.id == "os" && c.status == "ok"));
        assert!(report.checks.iter().any(|c| c.id == "database"));
    }
}
