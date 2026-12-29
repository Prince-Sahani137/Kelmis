#[cfg(test)]
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
#[cfg(test)]
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;

// Unix millis. Stored as plain integers in SQLite; the frontend does the pretty formatting.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Scrubs anything that looks like a credential from text headed for the UI or an error message.
/// The regexes get compiled on every call, which is fine because this only runs when something goes wrong.
pub fn redact_secrets(input: &str) -> String {
    let mut out = input.to_string();
    let patterns = [
        r"(?i)bearer\s+[A-Za-z0-9._\-]{6,}",
        r"sk-[A-Za-z0-9_\-]{8,}",
        r"sk-ant-[A-Za-z0-9_\-]{8,}",
        r"AIza[0-9A-Za-z_\-]{20,}",
        r"gh[pousr]_[A-Za-z0-9]{20,}",
        r"github_pat_[A-Za-z0-9_]{20,}",
        r"xox[baprs]-[A-Za-z0-9\-]{10,}",
        r#"(?i)(api[_-]?key|token|secret|password)(\s*[:=]\s*)["']?[^\s"',}]{6,}"#,
    ];
    for (i, p) in patterns.iter().enumerate() {
        if let Ok(re) = regex::Regex::new(p) {
            let replacement = if i == patterns.len() - 1 { "$1$2[redacted]" } else { "[redacted]" };
            out = re.replace_all(&out, replacement).to_string();
        }
    }
    out
}

// Loopback only. "localhost.evil.com" does not count, and that's very much on purpose.
fn is_local_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]")
}

/// Remote provider endpoints must be HTTPS. Plain http is a localhost-only vibe (Ollama, mock servers, etc.).
pub fn validate_base_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Base URL is required.".into());
    }
    let url = Url::parse(trimmed).map_err(|_| "That is not a valid URL.".to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Only http:// and https:// URLs are supported.".into());
    }
    let host = url.host_str().ok_or_else(|| "The URL needs a host.".to_string())?;
    if url.scheme() == "http" && !is_local_host(host) {
        return Err("Use https:// for remote endpoints (http:// is only allowed for localhost).".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Do not put credentials in the URL; store API keys in the keyring.".into());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("The base URL must not contain a query string or fragment.".into());
    }
    Ok(trimmed.trim_end_matches('/').to_string())
}

/// Same rules as [validate_base_url], except a query string is allowed here — some hosted MCP servers need one.
/// Credentials in the URL are still a no.
pub fn validate_mcp_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Server URL is required.".into());
    }
    let url = Url::parse(trimmed).map_err(|_| "That is not a valid URL.".to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Only http:// and https:// MCP endpoints are supported.".into());
    }
    let host = url.host_str().ok_or_else(|| "The URL needs a host.".to_string())?;
    if url.scheme() == "http" && !is_local_host(host) {
        return Err("Use https:// for remote MCP servers (http:// is only allowed for localhost).".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Do not put credentials in the URL; use the token field instead.".into());
    }
    Ok(trimmed.to_string())
}

/// Canonicalises and validates a workspace directory.
pub fn validate_workspace(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Workspace path is required.".into());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("Choose an absolute folder path.".into());
    }
    let canon = path.canonicalize().map_err(|_| "That folder does not exist.".to_string())?;
    if !canon.is_dir() {
        return Err("That path is not a folder.".into());
    }
    // "/" is not a workspace, it's a war crime. Make the user pick an actual project folder.
    if canon.parent().is_none() {
        return Err("The filesystem root cannot be used as a workspace.".into());
    }
    Ok(canon)
}

/// Resolves a relative path inside [root], rejecting traversal, absolute paths and symlink escapes.
/// Also blocks access to `.git` internals.
pub fn resolve_in_workspace(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let rel = relative.trim();
    if rel.is_empty() {
        return Err("A file path is required.".into());
    }
    if rel.contains('\0') {
        return Err("Invalid file path.".into());
    }
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() {
        return Err("Absolute paths are not allowed; use a path inside the workspace.".into());
    }
    for comp in rel_path.components() {
        match comp {
            Component::Normal(part) => {
                if part == ".git" {
                    return Err("Access to .git internals is blocked.".into());
                }
            }
            Component::CurDir => {}
            _ => return Err("That path escapes the workspace.".into()),
        }
    }
    let root = root.canonicalize().map_err(|_| "Workspace no longer exists.".to_string())?;
    let candidate = root.join(rel_path);
    // Resolve symlinks before trusting the path. A link inside the repo pointing at ~/.ssh is the classic move.
    if candidate.exists() {
        let canon = candidate.canonicalize().map_err(|_| "Could not resolve that path.".to_string())?;
        if !canon.starts_with(&root) {
            return Err("That path is outside the workspace.".into());
        }
        return Ok(canon);
    }
    // File doesn't exist yet (new file), so walk up to the nearest existing folder and make sure it's still inside the workspace.
    let mut ancestor = candidate.parent();
    while let Some(p) = ancestor {
        if p.exists() {
            let canon = p.canonicalize().map_err(|_| "Could not resolve that path.".to_string())?;
            if !canon.starts_with(&root) {
                return Err("That path is outside the workspace.".into());
            }
            break;
        }
        ancestor = p.parent();
    }
    Ok(candidate)
}

/// Normalises a relative path for display/storage (forward slashes, no leading `./`).
pub fn normalize_relative(relative: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    for comp in Path::new(relative.trim()).components() {
        if let Component::Normal(p) = comp {
            parts.push(p.to_string_lossy().to_string());
        }
    }
    parts.join("/")
}

pub fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in input.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() { "server".into() } else { trimmed.chars().take(48).collect() }
}

/// Credential storage. Production uses the Linux Secret Service; tests use an in-memory store.
pub trait SecretStore: Send + Sync {
    fn set(&self, key: &str, value: &str) -> Result<(), String>;
    fn get(&self, key: &str) -> Result<Option<String>, String>;
    fn delete(&self, key: &str) -> Result<(), String>;
}

pub struct KeyringStore;

fn env_name(key: &str) -> String {
    let mut out = String::from("KELMIS_");
    for ch in key.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_uppercase());
        } else {
            out.push('_');
        }
    }
    out
}

impl KeyringStore {
    fn entry(key: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new("dev.kelmis.desktop", key).map_err(|e| format!("Secret Service unavailable: {e}"))
    }
}

impl SecretStore for KeyringStore {
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        let entry = Self::entry(key)?;
        entry
            .set_password(value)
            .map_err(|e| format!("Could not save to the system keyring (Secret Service): {e}"))
    }

    fn get(&self, key: &str) -> Result<Option<String>, String> {
        // Environment variables are an explicit, non-persistent override for headless/CI use.
        if let Ok(v) = std::env::var(env_name(key)) {
            if !v.trim().is_empty() {
                return Ok(Some(v));
            }
        }
        // Legacy KELMIS_* variables were previously Nivora; keep honouring them on the same machine.
        let legacy_env = env_name(key).replacen("KELMIS_", "NIVORA_", 1);
        if let Ok(v) = std::env::var(legacy_env) {
            if !v.trim().is_empty() {
                return Ok(Some(v));
            }
        }
        let entry = Self::entry(key)?;
        match entry.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => {
                // Secrets saved before the rename live under the old service name; migrate on read.
                let Ok(old) = keyring::Entry::new("dev.nivora.desktop", key) else {
                    return Ok(None);
                };
                match old.get_password() {
                    Ok(v) => {
                        let _ = entry.set_password(&v);
                        Ok(Some(v))
                    }
                    Err(keyring::Error::NoEntry) => Ok(None),
                    Err(e) => Err(format!("Could not read from the system keyring (Secret Service): {e}")),
                }
            }
            Err(e) => Err(format!("Could not read from the system keyring (Secret Service): {e}")),
        }
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        let entry = Self::entry(key)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("Could not delete from the system keyring: {e}")),
        }
    }
}

#[cfg(test)]
#[derive(Default)]
pub struct MemoryStore {
    values: Mutex<HashMap<String, String>>,
}

#[cfg(test)]
impl SecretStore for MemoryStore {
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.values.lock().unwrap().insert(key.to_string(), value.to_string());
        Ok(())
    }
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.values.lock().unwrap().get(key).cloned())
    }
    fn delete(&self, key: &str) -> Result<(), String> {
        self.values.lock().unwrap().remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_urls() {
        assert_eq!(validate_base_url("https://api.openai.com/v1/").unwrap(), "https://api.openai.com/v1");
        assert!(validate_base_url("http://api.example.com/v1").is_err());
        assert_eq!(validate_base_url("http://127.0.0.1:11434/v1").unwrap(), "http://127.0.0.1:11434/v1");
        assert!(validate_base_url("https://user:pass@example.com").is_err());
        assert!(validate_base_url("ftp://example.com").is_err());
        assert!(validate_base_url("https://example.com/v1?x=1").is_err());
        assert!(validate_mcp_url("https://mcp.example.com/mcp?key=abc").is_ok());
        assert!(validate_mcp_url("http://mcp.example.com/mcp").is_err());
    }

    #[test]
    fn confines_paths_and_blocks_symlink_escape() {
        let dir = std::env::temp_dir().join(format!("nivora-sec-{}", uuid::Uuid::new_v4()));
        let outside = std::env::temp_dir().join(format!("nivora-out-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main() {}").unwrap();
        std::fs::write(outside.join("secret.txt"), "secret").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.join("secret.txt"), dir.join("link.txt")).unwrap();

        assert!(resolve_in_workspace(&dir, "src/main.rs").is_ok());
        assert!(resolve_in_workspace(&dir, "src/new.rs").is_ok());
        assert!(resolve_in_workspace(&dir, "../outside.txt").is_err());
        assert!(resolve_in_workspace(&dir, "/etc/passwd").is_err());
        assert!(resolve_in_workspace(&dir, ".git/config").is_err());
        #[cfg(unix)]
        assert!(resolve_in_workspace(&dir, "link.txt").is_err());

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn redacts_common_secrets() {
        let s = redact_secrets("Authorization: Bearer abcdef123456 and sk-1234567890abcdef and api_key=supersecret");
        assert!(!s.contains("abcdef123456"));
        assert!(!s.contains("sk-1234567890abcdef"));
        assert!(!s.contains("supersecret"));
        assert!(s.contains("[redacted]"));
    }

    #[test]
    fn memory_store_roundtrip() {
        let store = MemoryStore::default();
        assert_eq!(store.get("provider:openai").unwrap(), None);
        store.set("provider:openai", "sk-test").unwrap();
        assert_eq!(store.get("provider:openai").unwrap().as_deref(), Some("sk-test"));
        store.delete("provider:openai").unwrap();
        assert_eq!(store.get("provider:openai").unwrap(), None);
    }
}
