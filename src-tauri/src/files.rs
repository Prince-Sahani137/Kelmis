use crate::security::{normalize_relative, resolve_in_workspace};
use encoding_rs::{UTF_16BE, UTF_16LE, WINDOWS_1252};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use walkdir::WalkDir;

pub const MAX_EDIT_FILE_BYTES: usize = 2 * 1024 * 1024;

const IGNORED_DIRS: &[&str] = &[
    ".git", "node_modules", "build", "dist", "target", ".gradle", ".idea", ".next", "out", ".venv", "venv",
    "__pycache__", ".cache", ".dart_tool", "vendor", ".svelte-kit", ".nuxt", "coverage",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileContent {
    pub relative: String,
    pub text: String,
    pub encoding: String,
    pub eol: String,
    pub language: String,
    pub size: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileWriteResult {
    pub relative: String,
    pub size: u64,
    pub saved_at: i64,
}

// Extension first, vibes second: Dockerfile, Makefile and HTML that forgot its extension get caught by name/content.
// shortcut: no tree-sitter or shebang sniffing — add that if the editor ever needs to be smarter than CodeMirror.
pub fn detect_language(relative: &str, text: &str) -> String {
    let name = relative.rsplit('/').next().unwrap_or(relative).to_lowercase();
    let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    let lang = match ext {
        "rs" => "rust",
        "ts" | "tsx" | "mts" | "cts" => "typescript",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "json" | "jsonc" => "json",
        "html" | "htm" => "html",
        "css" | "scss" | "less" => "css",
        "md" | "mdx" | "markdown" => "markdown",
        "py" | "pyi" => "python",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" | "hh" => "cpp",
        "go" => "go",
        "sh" | "bash" | "zsh" | "fish" => "shell",
        "yml" | "yaml" => "yaml",
        "xml" | "svg" | "plist" => "xml",
        "sql" => "sql",
        "toml" => "toml",
        "rb" => "ruby",
        "php" => "php",
        "swift" => "swift",
        "cs" => "csharp",
        "lua" => "lua",
        "txt" | "log" => "text",
        _ => {
            if name == "dockerfile" || name.starts_with("dockerfile.") {
                "dockerfile"
            } else if name == "makefile" || name == "justfile" {
                "shell"
            } else if text.trim_start().starts_with("<html") || text.trim_start().starts_with("<!doctype html") {
                "html"
            } else {
                "text"
            }
        }
    };
    lang.to_string()
}

fn decode_bytes(bytes: &[u8]) -> Result<(String, String), String> {
    // BOM first (Windows editors love leaving one behind), then strict UTF-8, then Windows-1252 as a last resort.
    if bytes.len() > MAX_EDIT_FILE_BYTES {
        return Err(format!("File is too large to edit (limit {} KB).", MAX_EDIT_FILE_BYTES / 1024));
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let text = std::str::from_utf8(&bytes[3..]).map_err(|_| "File has an invalid UTF-8 byte sequence.".to_string())?;
        return Ok((text.to_string(), "utf-8-bom".into()));
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let (text, _, _) = UTF_16LE.decode(&bytes[2..]);
        if text.contains('\0') { return Err("This looks like a binary file.".into()); }
        return Ok((text.into_owned(), "utf-16le".into()));
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let (text, _, _) = UTF_16BE.decode(&bytes[2..]);
        if text.contains('\0') { return Err("This looks like a binary file.".into()); }
        return Ok((text.into_owned(), "utf-16be".into()));
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        if text.contains('\0') { return Err("This looks like a binary file.".into()); }
        return Ok((text.to_string(), "utf-8".into()));
    }
    // Not valid UTF-8. A pile of NUL bytes means binary; otherwise assume an old Windows-1252 file and move on.
    if bytes.iter().take(8192).filter(|b| **b == 0).count() > 2 {
        return Err("This looks like a binary file.".into());
    }
    let (text, _, _) = WINDOWS_1252.decode(bytes);
    Ok((text.into_owned(), "windows-1252".into()))
}

fn encode_text(text: &str, encoding: &str, eol: &str) -> Result<Vec<u8>, String> {
    // Internally everything is LF. Re-apply the file's original line endings on save so git diffs stay clean.
    let normalized = text.replace("\r\n", "\n");
    let with_eol = if eol == "\r\n" { normalized.replace('\n', "\r\n") } else { normalized };
    match encoding {
        "utf-8" => Ok(with_eol.into_bytes()),
        "utf-8-bom" => {
            let mut out = vec![0xEF, 0xBB, 0xBF];
            out.extend_from_slice(with_eol.as_bytes());
            Ok(out)
        }
        "utf-16le" => {
            let mut out = vec![0xFF, 0xFE];
            for unit in with_eol.encode_utf16() {
                out.extend_from_slice(&unit.to_le_bytes());
            }
            Ok(out)
        }
        "utf-16be" => {
            let mut out = vec![0xFE, 0xFF];
            for unit in with_eol.encode_utf16() {
                out.extend_from_slice(&unit.to_be_bytes());
            }
            Ok(out)
        }
        "windows-1252" => {
            let (bytes, _, had_errors) = WINDOWS_1252.encode(&with_eol);
            if had_errors {
                return Err("Some characters cannot be saved in Windows-1252. Convert the file to UTF-8 first.".into());
            }
            Ok(bytes.into_owned())
        }
        other => Err(format!("Unsupported text encoding: {other}")),
    }
}

/// Lists editable files under [root]. Skips build output, hidden folders and symlinks.
/// `.github` gets a pass on the hidden-folder rule because workflow files are things people actually edit.
pub fn list_workspace_files(root: &Path, limit: usize) -> Vec<String> {
    let root = match root.canonicalize() {
        Ok(r) => r,
        Err(_) => return vec![],
    };
    let mut out: Vec<String> = Vec::new();
    let walker = WalkDir::new(&root).max_depth(8).follow_links(false).into_iter().filter_entry(|e| {
        if e.depth() == 0 {
            return true;
        }
        let name = e.file_name().to_string_lossy();
        if e.file_type().is_dir() {
            !IGNORED_DIRS.contains(&name.as_ref()) && (!name.starts_with('.') || name == ".github")
        } else {
            true
        }
    });
    for entry in walker.flatten() {
        if out.len() >= limit {
            break;
        }
        if entry.depth() == 0 || !entry.file_type().is_file() || entry.path_is_symlink() {
            continue;
        }
        if let Ok(rel) = entry.path().strip_prefix(&root) {
            let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
            out.push(parts.join("/"));
        }
    }
    out.sort_by_key(|s| s.to_lowercase());
    out
}

#[derive(Clone, Debug, Serialize)]
pub struct TextMatch {
    pub path: String,
    pub line: u32,
    pub text: String,
}

/// Case-insensitive text search across editable workspace files (capped so huge repos stay quick).
pub fn search_workspace_text(root: &Path, query: &str, limit: usize) -> Vec<TextMatch> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let limit = limit.clamp(1, 200);
    let mut out = Vec::new();
    let mut scanned = 0usize;
    for rel in list_workspace_files(root, 2000) {
        if out.len() >= limit || scanned > 8 * 1024 * 1024 {
            break;
        }
        let path = root.join(&rel);
        let Ok(meta) = fs::metadata(&path) else { continue };
        if meta.len() > 512 * 1024 {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else { continue };
        scanned += bytes.len();
        let Ok(text) = std::str::from_utf8(&bytes) else { continue };
        if text.contains('\0') {
            continue;
        }
        for (i, line) in text.lines().enumerate() {
            if line.to_lowercase().contains(&q) {
                out.push(TextMatch {
                    path: rel.clone(),
                    line: (i + 1) as u32,
                    text: line.trim().chars().take(160).collect(),
                });
                if out.len() >= limit {
                    break;
                }
            }
        }
    }
    out
}

/// Validates the raw relative path (rejecting traversal) before producing the display path.
fn resolve_relative(root: &Path, relative: &str) -> Result<(String, PathBuf), String> {
    let raw = relative.trim();
    let path = resolve_in_workspace(root, raw)?;
    Ok((normalize_relative(raw), path))
}

pub fn read_workspace_file(root: &Path, relative: &str) -> Result<FileContent, String> {
    let (rel, path) = resolve_relative(root, relative)?;
    let meta = fs::metadata(&path).map_err(|_| "That file does not exist.".to_string())?;
    if !meta.is_file() {
        return Err("That path is not a file.".into());
    }
    if meta.len() as usize > MAX_EDIT_FILE_BYTES {
        return Err(format!("File is too large to edit (limit {} KB).", MAX_EDIT_FILE_BYTES / 1024));
    }
    let bytes = fs::read(&path).map_err(|e| format!("Could not read file: {e}"))?;
    let (raw_text, encoding) = decode_bytes(&bytes)?;
    let eol = if raw_text.contains("\r\n") { "\r\n" } else { "\n" };
    let text = raw_text.replace("\r\n", "\n");
    let language = detect_language(&rel, &text);
    Ok(FileContent { relative: rel, text, encoding, eol: eol.to_string(), language, size: meta.len() })
}

pub fn write_workspace_file(root: &Path, relative: &str, text: &str, encoding: &str, eol: &str) -> Result<FileWriteResult, String> {
    let raw = relative.trim();
    let (rel, path) = resolve_relative(root, raw)?;
    let bytes = encode_text(text, encoding, eol)?;
    if bytes.len() > MAX_EDIT_FILE_BYTES {
        return Err(format!("File is too large to save (limit {} KB).", MAX_EDIT_FILE_BYTES / 1024));
    }
    let parent = path.parent().ok_or_else(|| "Invalid file path.".to_string())?;
    fs::create_dir_all(parent).map_err(|e| format!("Could not create folder: {e}"))?;
    // Re-check after creating parents so a symlinked directory cannot redirect the write.
    let resolved = resolve_in_workspace(root, raw)?;
    let existing_perms = fs::metadata(&resolved).ok().map(|m| m.permissions());
    // Write to a sibling temp file, then rename over the original: a crash mid-save leaves the old file intact. atomic-ish, no cap.
    let tmp = parent.join(format!(".{}.kelmis.tmp", path.file_name().and_then(|n| n.to_str()).unwrap_or("file")));
    fs::write(&tmp, &bytes).map_err(|e| format!("Could not write file: {e}"))?;
    if let Some(perms) = existing_perms {
        let _ = fs::set_permissions(&tmp, perms);
    }
    fs::rename(&tmp, &resolved).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Could not save file: {e}")
    })?;
    Ok(FileWriteResult { relative: rel, size: bytes.len() as u64, saved_at: crate::security::now_ms() })
}

pub fn create_workspace_file(root: &Path, relative: &str) -> Result<FileContent, String> {
    let raw = relative.trim();
    let (rel, path) = resolve_relative(root, raw)?;
    if path.exists() {
        return Err("A file with that name already exists.".into());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Could not create folder: {e}"))?;
    }
    let resolved = resolve_in_workspace(root, raw)?;
    fs::write(&resolved, b"").map_err(|e| format!("Could not create file: {e}"))?;
    read_workspace_file(root, &rel)
}

pub fn delete_workspace_file(root: &Path, relative: &str) -> Result<(), String> {
    let (_rel, path) = resolve_relative(root, relative)?;
    if !path.is_file() {
        return Err("That file does not exist.".into());
    }
    fs::remove_file(&path).map_err(|e| format!("Could not delete file: {e}"))
}

// Live preview: a tiny static file server on 127.0.0.1 with a random port, so it never fights
// whatever dev server is already running. It only ever serves files inside the workspace.

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PreviewInfo {
    pub url: String,
    pub port: u16,
    pub root: String,
}

pub struct PreviewServer {
    pub info: PreviewInfo,
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl PreviewServer {
    pub fn start(root: &Path) -> Result<Self, String> {
        let root = root.canonicalize().map_err(|_| "Workspace no longer exists.".to_string())?;
        let server = tiny_http::Server::http(("127.0.0.1", 0)).map_err(|e| format!("Could not start preview server: {e}"))?;
        let port = server.server_addr().to_ip().map(|a| a.port()).ok_or_else(|| "Could not determine preview port.".to_string())?;
        let shutdown = Arc::new(AtomicBool::new(false));
        let flag = shutdown.clone();
        let serve_root = root.clone();
        let handle = std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                match server.recv_timeout(Duration::from_millis(200)) {
                    Ok(Some(request)) => handle_preview_request(request, &serve_root),
                    Ok(None) => continue,
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            info: PreviewInfo { url: format!("http://127.0.0.1:{port}"), port, root: root.to_string_lossy().to_string() },
            shutdown,
            handle: Some(handle),
        })
    }

    pub fn stop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for PreviewServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn preview_response(status: u16, content_type: &str, body: Vec<u8>, head_only: bool) -> tiny_http::Response<std::io::Cursor<Vec<u8>>> {
    let data = if head_only { Vec::new() } else { body };
    let mut resp = tiny_http::Response::from_data(data).with_status_code(status);
    if let Ok(h) = tiny_http::Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes()) {
        resp = resp.with_header(h);
    }
    if let Ok(h) = tiny_http::Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..]) {
        resp = resp.with_header(h);
    }
    resp
}

fn handle_preview_request(request: tiny_http::Request, root: &Path) {
    let method = request.method().clone();
    let head_only = method == tiny_http::Method::Head;
    if method != tiny_http::Method::Get && !head_only {
        let _ = request.respond(preview_response(405, "text/plain; charset=utf-8", b"Method not allowed".to_vec(), false));
        return;
    }
    let raw_url = request.url().to_string();
    let path_part = raw_url.split('?').next().unwrap_or("/").split('#').next().unwrap_or("/");
    let decoded = percent_decode_str(path_part).decode_utf8_lossy().to_string();
    let rel = decoded.trim_start_matches('/');
    let rel = if rel.is_empty() { "index.html" } else { rel };

    let mut target = match resolve_in_workspace(root, rel) {
        Ok(p) => p,
        Err(_) => {
            let _ = request.respond(preview_response(404, "text/plain; charset=utf-8", b"Not found".to_vec(), head_only));
            return;
        }
    };
    if target.is_dir() {
        target = target.join("index.html");
    }
    if !target.is_file() && !Path::new(rel).extension().is_some() {
        // SPA-style fallback: /settings has no file extension, so hand it index.html and let the router deal with it.
        let fallback = root.join("index.html");
        if fallback.is_file() {
            target = fallback;
        }
    }
    if !target.is_file() {
        let _ = request.respond(preview_response(404, "text/plain; charset=utf-8", b"Not found".to_vec(), head_only));
        return;
    }
    // Canonicalize one last time (covers the index.html fallback and symlinked files) and make sure we didn't escape.
    let canon = match target.canonicalize() {
        Ok(c) if c.starts_with(root) => c,
        _ => {
            let _ = request.respond(preview_response(403, "text/plain; charset=utf-8", b"Forbidden".to_vec(), head_only));
            return;
        }
    };
    match fs::File::open(&canon) {
        Ok(mut file) => {
            let mut data = Vec::new();
            if file.read_to_end(&mut data).is_err() {
                let _ = request.respond(preview_response(500, "text/plain; charset=utf-8", b"Read error".to_vec(), head_only));
                return;
            }
            let mime = mime_guess::from_path(&canon).first_or_octet_stream();
            let ct = if mime.type_() == "text" || mime.subtype() == "javascript" || mime.subtype() == "json" || mime.subtype() == "xml" {
                format!("{mime}; charset=utf-8")
            } else {
                mime.to_string()
            };
            let _ = request.respond(preview_response(200, &ct, data, head_only));
        }
        Err(_) => {
            let _ = request.respond(preview_response(404, "text/plain; charset=utf-8", b"Not found".to_vec(), head_only));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nivora-files-{tag}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn lists_files_skipping_build_and_hidden_folders() {
        let dir = temp_dir("list");
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::create_dir_all(dir.join("node_modules/pkg")).unwrap();
        fs::create_dir_all(dir.join(".hidden")).unwrap();
        fs::write(dir.join("src/main.rs"), "fn main() {}").unwrap();
        fs::write(dir.join("README.md"), "# Hi").unwrap();
        fs::write(dir.join("node_modules/pkg/index.js"), "x").unwrap();
        fs::write(dir.join(".hidden/a.txt"), "x").unwrap();
        let files = list_workspace_files(&dir, 100);
        assert_eq!(files, vec!["README.md", "src/main.rs"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_and_writes_preserving_encoding_and_eol() {
        let dir = temp_dir("rw");
        fs::write(dir.join("crlf.txt"), b"one\r\ntwo\r\n").unwrap();
        let content = read_workspace_file(&dir, "crlf.txt").unwrap();
        assert_eq!(content.text, "one\ntwo\n");
        assert_eq!(content.eol, "\r\n");
        assert_eq!(content.encoding, "utf-8");
        write_workspace_file(&dir, "crlf.txt", "one\ntwo\nthree\n", "utf-8", "\r\n").unwrap();
        assert_eq!(fs::read(dir.join("crlf.txt")).unwrap(), b"one\r\ntwo\r\nthree\r\n");

        // UTF-8 BOM preserved.
        fs::write(dir.join("bom.txt"), [0xEF, 0xBB, 0xBF, b'h', b'i']).unwrap();
        let bom = read_workspace_file(&dir, "bom.txt").unwrap();
        assert_eq!(bom.encoding, "utf-8-bom");
        assert_eq!(bom.text, "hi");
        write_workspace_file(&dir, "bom.txt", "bye", "utf-8-bom", "\n").unwrap();
        assert_eq!(fs::read(dir.join("bom.txt")).unwrap(), [0xEF, 0xBB, 0xBF, b'b', b'y', b'e']);

        // Windows-1252 fallback for non-UTF-8 bytes.
        fs::write(dir.join("latin.txt"), [0x63, 0x61, 0x66, 0xE9]).unwrap();
        let latin = read_workspace_file(&dir, "latin.txt").unwrap();
        assert_eq!(latin.encoding, "windows-1252");
        assert_eq!(latin.text, "café");
        write_workspace_file(&dir, "latin.txt", "café!", "windows-1252", "\n").unwrap();
        assert_eq!(fs::read(dir.join("latin.txt")).unwrap(), [0x63, 0x61, 0x66, 0xE9, 0x21]);
        assert!(write_workspace_file(&dir, "latin.txt", "日本語", "windows-1252", "\n").is_err());

        // Binary and oversized files are rejected.
        fs::write(dir.join("bin.dat"), [0u8, 0, 0, 1, 2]).unwrap();
        assert!(read_workspace_file(&dir, "bin.dat").is_err());
        assert!(read_workspace_file(&dir, "../etc/passwd").is_err());
        assert!(write_workspace_file(&dir, "../escape.txt", "x", "utf-8", "\n").is_err());

        let created = create_workspace_file(&dir, "new/notes.md").unwrap();
        assert_eq!(created.language, "markdown");
        assert!(create_workspace_file(&dir, "new/notes.md").is_err());
        delete_workspace_file(&dir, "new/notes.md").unwrap();
        assert!(!dir.join("new/notes.md").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn preview_server_serves_workspace_and_blocks_traversal() {
        let dir = temp_dir("preview");
        fs::write(dir.join("index.html"), "<h1>Hello preview</h1>").unwrap();
        fs::write(dir.join("app.js"), "console.log('ok')").unwrap();
        let server = PreviewServer::start(&dir).unwrap();
        let base = server.info.url.clone();
        let body = reqwest::blocking::get(format!("{base}/index.html")).unwrap().text().unwrap();
        assert!(body.contains("Hello preview"));
        let js = reqwest::blocking::get(format!("{base}/app.js")).unwrap();
        assert!(js.headers()["content-type"].to_str().unwrap().contains("javascript"));
        let spa = reqwest::blocking::get(format!("{base}/some/route")).unwrap();
        assert_eq!(spa.status().as_u16(), 200);
        let missing = reqwest::blocking::get(format!("{base}/missing.js")).unwrap();
        assert_eq!(missing.status().as_u16(), 404);
        let traversal = reqwest::blocking::get(format!("{base}/..%2f..%2fetc/passwd")).unwrap();
        assert_eq!(traversal.status().as_u16(), 404);
        drop(server);
        let _ = fs::remove_dir_all(&dir);
    }
}
