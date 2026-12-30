use crate::security::redact_secrets;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct GitCommit {
    pub sha: String,
    pub author: String,
    pub email: String,
    pub date: String,
    pub subject: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DiffLineType {
    Context,
    Added,
    Removed,
    Meta,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DiffLine {
    #[serde(rename = "type")]
    pub kind: DiffLineType,
    pub text: String,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DiffHunk {
    pub header: String,
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DiffFile {
    pub old_path: String,
    pub new_path: String,
    pub status: String,
    pub binary: bool,
    pub hunks: Vec<DiffHunk>,
    pub additions: u32,
    pub deletions: u32,
    #[serde(default)]
    pub staged: bool,
    #[serde(default)]
    pub unstaged: bool,
}

impl DiffFile {
    pub fn path(&self) -> &str {
        if self.new_path.is_empty() { &self.old_path } else { &self.new_path }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CommitDetail {
    pub commit: GitCommit,
    pub body: String,
    pub files: Vec<DiffFile>,
}

pub fn is_valid_commit_sha(sha: &str) -> bool {
    let s = sha.trim();
    (4..=64).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Parses `git log --pretty=format:%H%x1f%an%x1f%ae%x1f%aI%x1f%s%x1e`.
pub fn parse_git_log(output: &str) -> Vec<GitCommit> {
    let mut out = Vec::new();
    for record in output.split('\u{1e}') {
        let clean = record.trim_matches(|c| c == '\n' || c == '\r');
        if clean.trim().is_empty() {
            continue;
        }
        let parts: Vec<&str> = clean.split('\u{1f}').collect();
        if parts.len() < 5 {
            continue;
        }
        let sha = parts[0].trim();
        if !is_valid_commit_sha(sha) {
            continue;
        }
        out.push(GitCommit {
            sha: sha.to_string(),
            author: parts[1].trim().to_string(),
            email: parts[2].trim().to_string(),
            date: parts[3].trim().to_string(),
            subject: parts[4..].join("\u{1f}").trim().to_string(),
        });
    }
    out
}

fn unquote_git_path(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => {}
            }
        }
        out
    } else {
        s.to_string()
    }
}

fn strip_diff_prefix(path: &str) -> String {
    let p = unquote_git_path(path);
    if let Some(rest) = p.strip_prefix("a/") {
        rest.to_string()
    } else if let Some(rest) = p.strip_prefix("b/") {
        rest.to_string()
    } else {
        p
    }
}

/// Parses unified `git show` / `git diff` output into files and hunks, by hand.
/// Diff output is one of those formats where 99% of lines are easy and the last 1% is "\\ No newline at end of file".
pub fn parse_unified_diff(text: &str) -> Vec<DiffFile> {
    let hunk_re = Regex::new(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@(.*)$").unwrap();
    let mut files: Vec<DiffFile> = Vec::new();
    let mut current: Option<DiffFile> = None;
    let mut hunks: Vec<DiffHunk> = Vec::new();
    let mut hunk: Option<DiffHunk> = None;
    let mut old_line: u32 = 0;
    let mut new_line: u32 = 0;

    fn flush_hunk(hunk: &mut Option<DiffHunk>, hunks: &mut Vec<DiffHunk>) {
        if let Some(h) = hunk.take() {
            hunks.push(h);
        }
    }
    fn flush_file(current: &mut Option<DiffFile>, hunks: &mut Vec<DiffHunk>, hunk: &mut Option<DiffHunk>, files: &mut Vec<DiffFile>) {
        flush_hunk(hunk, hunks);
        if let Some(mut f) = current.take() {
            f.additions = hunks.iter().flat_map(|h| h.lines.iter()).filter(|l| l.kind == DiffLineType::Added).count() as u32;
            f.deletions = hunks.iter().flat_map(|h| h.lines.iter()).filter(|l| l.kind == DiffLineType::Removed).count() as u32;
            f.hunks = std::mem::take(hunks);
            files.push(f);
        }
        hunks.clear();
    }

    for raw in text.split('\n') {
        let line = raw.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("diff --git ") {
            flush_file(&mut current, &mut hunks, &mut hunk, &mut files);
            let (old_path, new_path) = if let Some(idx) = rest.find(" b/") {
                let old = rest[..idx].trim().trim_start_matches("a/").to_string();
                let new = rest[idx + 3..].trim().to_string();
                (unquote_git_path(&old), unquote_git_path(&new))
            } else {
                (rest.to_string(), rest.to_string())
            };
            current = Some(DiffFile { old_path, new_path, status: "modified".into(), binary: false, hunks: vec![], additions: 0, deletions: 0, staged: false, unstaged: false });
            continue;
        }
        let Some(file) = current.as_mut() else { continue };
        if hunk.is_some() {
            if let Some(caps) = hunk_re.captures(line) {
                flush_hunk(&mut hunk, &mut hunks);
                let old_start: u32 = caps[1].parse().unwrap_or(0);
                let old_count: u32 = caps.get(2).map(|m| m.as_str().parse().unwrap_or(1)).unwrap_or(1);
                let new_start: u32 = caps[3].parse().unwrap_or(0);
                let new_count: u32 = caps.get(4).map(|m| m.as_str().parse().unwrap_or(1)).unwrap_or(1);
                old_line = old_start;
                new_line = new_start;
                hunk = Some(DiffHunk { header: line.to_string(), old_start, old_count, new_start, new_count, lines: Vec::new() });
                continue;
            }
            let h = hunk.as_mut().unwrap();
            if let Some(rest) = line.strip_prefix('+') {
                h.lines.push(DiffLine { kind: DiffLineType::Added, text: rest.to_string(), old_line: None, new_line: Some(new_line) });
                new_line += 1;
            } else if let Some(rest) = line.strip_prefix('-') {
                h.lines.push(DiffLine { kind: DiffLineType::Removed, text: rest.to_string(), old_line: Some(old_line), new_line: None });
                old_line += 1;
            } else if let Some(rest) = line.strip_prefix(' ') {
                h.lines.push(DiffLine { kind: DiffLineType::Context, text: rest.to_string(), old_line: Some(old_line), new_line: Some(new_line) });
                old_line += 1;
                new_line += 1;
            } else if line.starts_with('\\') {
                h.lines.push(DiffLine { kind: DiffLineType::Meta, text: line.to_string(), old_line: None, new_line: None });
            } else if line.is_empty() {
                // A blank context line whose leading space was stripped.
                h.lines.push(DiffLine { kind: DiffLineType::Context, text: String::new(), old_line: Some(old_line), new_line: Some(new_line) });
                old_line += 1;
                new_line += 1;
            }
            // Anything else (e.g. a trailing empty line after the hunk) is ignored.
            continue;
        }
        if let Some(caps) = hunk_re.captures(line) {
            let old_start: u32 = caps[1].parse().unwrap_or(0);
            let old_count: u32 = caps.get(2).map(|m| m.as_str().parse().unwrap_or(1)).unwrap_or(1);
            let new_start: u32 = caps[3].parse().unwrap_or(0);
            let new_count: u32 = caps.get(4).map(|m| m.as_str().parse().unwrap_or(1)).unwrap_or(1);
            old_line = old_start;
            new_line = new_start;
            hunk = Some(DiffHunk { header: line.to_string(), old_start, old_count, new_start, new_count, lines: Vec::new() });
            continue;
        }
        if line.starts_with("new file mode") {
            file.status = "added".into();
        } else if line.starts_with("deleted file mode") {
            file.status = "deleted".into();
        } else if let Some(rest) = line.strip_prefix("rename from ") {
            file.old_path = unquote_git_path(rest);
            file.status = "renamed".into();
        } else if let Some(rest) = line.strip_prefix("rename to ") {
            file.new_path = unquote_git_path(rest);
            file.status = "renamed".into();
        } else if line.starts_with("Binary files ") || line == "GIT binary patch" {
            file.binary = true;
        } else if let Some(rest) = line.strip_prefix("--- ") {
            if rest.trim() != "/dev/null" {
                file.old_path = strip_diff_prefix(rest);
            }
        } else if let Some(rest) = line.strip_prefix("+++ ") {
            if rest.trim() != "/dev/null" {
                file.new_path = strip_diff_prefix(rest);
            }
        }
    }
    flush_file(&mut current, &mut hunks, &mut hunk, &mut files);
    files
}

/// Compact text version of a diff for an AI prompt, with a hard character cap.
/// Truncation is silent-ish on purpose: the model gets as much as fits and we don't blow the context window.
pub fn format_diff_for_ai(files: &[DiffFile], max_chars: usize) -> String {
    let mut out = String::new();
    for f in files {
        let header = format!("FILE {} ({}, +{} -{})\n", f.path(), f.status, f.additions, f.deletions);
        if out.len() + header.len() + 2 > max_chars {
            break;
        }
        out.push_str(&header);
        if f.binary {
            out.push_str("(binary file)\n");
            continue;
        }
        for h in &f.hunks {
            if out.len() + h.header.len() + 2 > max_chars {
                break;
            }
            out.push_str(&h.header);
            out.push('\n');
            for l in &h.lines {
                if l.kind == DiffLineType::Meta {
                    continue;
                }
                let prefix = match l.kind {
                    DiffLineType::Added => '+',
                    DiffLineType::Removed => '-',
                    _ => ' ',
                };
                let row = format!("{prefix}{}\n", l.text);
                if out.len() + row.len() > max_chars {
                    out.push_str("… (diff truncated)\n");
                    return out;
                }
                out.push_str(&row);
            }
        }
    }
    out
}

pub struct GitService {
    root: PathBuf,
}

impl GitService {
    pub fn new(root: &Path) -> Self {
        Self { root: root.to_path_buf() }
    }

    pub fn git(&self, args: &[&str]) -> Result<String, String> {
        // core.quotepath=false keeps non-ASCII filenames readable instead of octal-escaped. git errors get scrubbed before they reach the UI.
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .arg("-c")
            .arg("core.quotepath=false")
            .args(args)
            // Fail with an error instead of waiting forever for a password.
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .map_err(|e| format!("Could not run git: {e}"))?;
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        if !output.status.success() {
            let msg = if stderr.trim().is_empty() { stdout.trim().to_string() } else { stderr.trim().to_string() };
            return Err(redact_secrets(&msg).chars().take(400).collect());
        }
        Ok(stdout)
    }

    pub fn is_repo(&self) -> bool {
        self.git(&["rev-parse", "--is-inside-work-tree"]).map(|s| s.trim() == "true").unwrap_or(false)
    }

    pub fn current_branch(&self) -> String {
        self.git(&["rev-parse", "--abbrev-ref", "HEAD"]).map(|s| s.trim().to_string()).unwrap_or_default()
    }

    pub fn log(&self, limit: u32) -> Result<Vec<GitCommit>, String> {
        if !self.is_repo() {
            return Err("This workspace is not a git repository.".into());
        }
        let n = limit.clamp(1, 500).to_string();
        let raw = self.git(&["log", "--all", "-n", &n, "--date=iso-strict", "--pretty=format:%H%x1f%an%x1f%ae%x1f%aI%x1f%s%x1e"])?;
        Ok(parse_git_log(&raw))
    }

    pub fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"]).map(|s| s.trim().to_string()).unwrap_or_default()
    }

    /// Moves the working tree to a commit in detached HEAD. The caller snapshots the workspace first.
    pub fn checkout_commit(&self, sha: &str) -> Result<String, String> {
        if !is_valid_commit_sha(sha) {
            return Err("Invalid commit id.".into());
        }
        if !self.is_repo() {
            return Err("This workspace is not a git repository.".into());
        }
        let full = self.git(&["rev-parse", "--verify", &format!("{sha}^{{commit}}")])?.trim().to_string();
        if !is_valid_commit_sha(&full) {
            return Err("Unknown commit.".into());
        }
        if full == self.head() {
            return Ok(format!("Workspace is already at commit {}.", &full[..7.min(full.len())]));
        }
        self.git(&["checkout", "--detach", &full])?;
        Ok(format!("Workspace moved to commit {} (detached HEAD).", &full[..7.min(full.len())]))
    }

    pub fn show(&self, sha: &str) -> Result<CommitDetail, String> {
        if !is_valid_commit_sha(sha) {
            return Err("Invalid commit id.".into());
        }
        if !self.is_repo() {
            return Err("This workspace is not a git repository.".into());
        }
        let full = self.git(&["rev-parse", "--verify", &format!("{sha}^{{commit}}")])?.trim().to_string();
        if !is_valid_commit_sha(&full) {
            return Err("Unknown commit.".into());
        }
        let meta = self.git(&["show", "-s", "--format=%H%x1f%an%x1f%ae%x1f%aI%x1f%s%x1f%B", &full])?;
        let parts: Vec<&str> = meta.split('\u{1f}').collect();
        let commit = GitCommit {
            sha: parts.first().map(|s| s.trim().to_string()).unwrap_or_else(|| full.clone()),
            author: parts.get(1).map(|s| s.trim().to_string()).unwrap_or_default(),
            email: parts.get(2).map(|s| s.trim().to_string()).unwrap_or_default(),
            date: parts.get(3).map(|s| s.trim().to_string()).unwrap_or_default(),
            subject: parts.get(4).map(|s| s.trim().to_string()).unwrap_or_default(),
        };
        let body = if parts.len() > 5 { parts[5..].join("\u{1f}").trim().to_string() } else { String::new() };
        let patch = self.git(&["show", "--format=", "--patch", "--no-color", "--no-ext-diff", "-m", "--first-parent", "--unified=3", &full])?;
        Ok(CommitDetail { commit, body, files: parse_unified_diff(&patch) })
    }

    pub fn working_diff(&self) -> Result<Vec<DiffFile>, String> {
        if !self.is_repo() {
            return Err("This workspace is not a git repository.".into());
        }
        let patch = match self.git(&["diff", "--no-color", "--no-ext-diff", "HEAD"]) {
            Ok(p) => p,
            Err(_) => self.git(&["diff", "--no-color", "--no-ext-diff", "--cached"]).unwrap_or_default(),
        };
        let mut files = parse_unified_diff(&patch);
        let statuses = self
            .git(&["status", "--porcelain=v1", "-z", "--untracked-files=all"])
            .map(|raw| parse_worktree_status(&raw))
            .unwrap_or_default();
        for file in &mut files {
            if let Some((staged, unstaged)) = statuses.get(file.path()) {
                file.staged = *staged;
                file.unstaged = *unstaged;
            }
        }
        // New files are listed by name only, so an untracked secret is never sent to an AI review.
        let untracked = self.git(&["ls-files", "--others", "--exclude-standard", "--full-name", "-z", ":/"])?;
        for path in untracked.split('\0').filter(|p| !p.is_empty()) {
            let (staged, unstaged) = statuses.get(path).copied().unwrap_or((false, true));
            files.push(DiffFile { old_path: path.into(), new_path: path.into(), status: "untracked".into(), binary: false, hunks: vec![], additions: 0, deletions: 0, staged, unstaged });
        }
        Ok(files)
    }

    /// Local branches, plus remote branches that have no local copy yet.
    pub fn branches(&self) -> Result<Vec<String>, String> {
        let raw = self.git(&["for-each-ref", "--format=%(refname)", "refs/heads", "refs/remotes"])?;
        let mut names: Vec<String> = raw
            .lines()
            .filter_map(|r| r.strip_prefix("refs/heads/").or_else(|| r.strip_prefix("refs/remotes/")?.split_once('/').map(|(_, b)| b)))
            .filter(|b| *b != "HEAD")
            .map(String::from)
            .collect();
        names.sort();
        names.dedup();
        Ok(names)
    }

    pub fn action(&self, action: &str, arg: &str) -> Result<String, String> {
        let arg = arg.trim();
        match action {
            "pull" => self.git(&["pull", "--ff-only"]),
            "switch" | "create" => {
                // A leading dash would be read by git as an option.
                if arg.is_empty() || arg.starts_with('-') {
                    return Err("Enter a valid branch name.".into());
                }
                if action == "create" {
                    self.git(&["switch", "-c", arg])
                } else {
                    self.git(&["switch", arg])
                }
            }
            "commit" => {
                if self.commit_changes(arg)? {
                    Ok("Committed.".into())
                } else {
                    Ok("Nothing to commit.".into())
                }
            }
            "commit_push" => self.commit_and_push(arg),
            _ => Err("Unknown git action.".into()),
        }
    }

    /// Commits staged files, or everything when nothing is staged. Returns false when the tree is clean.
    fn commit_changes(&self, message: &str) -> Result<bool, String> {
        if self.current_branch() == "HEAD" {
            return Err("You are on a detached HEAD. Create a branch first.".into());
        }
        if self.git(&["status", "--porcelain"])?.is_empty() {
            return Ok(false);
        }
        if message.trim().is_empty() {
            return Err("Write a commit message first.".into());
        }
        if self.git(&["diff", "--cached", "--name-only"])?.trim().is_empty() {
            self.git(&["add", "-A"])?;
        }
        self.git(&["commit", "-m", message])?;
        Ok(true)
    }

    fn commit_and_push(&self, message: &str) -> Result<String, String> {
        let committed = self.commit_changes(message)?;
        let pushed = if self.git(&["rev-parse", "--abbrev-ref", "@{u}"]).is_ok() {
            self.git(&["push"])
        } else {
            let remotes = self.git(&["remote"])?;
            let remote = remotes.lines().find(|r| *r == "origin").or_else(|| remotes.lines().next());
            match remote {
                Some(remote) => self.git(&["push", "-u", remote, "HEAD"]),
                None => Err("No remote is configured.".into()),
            }
        };
        match pushed {
            Ok(_) => Ok(if committed { "Committed and pushed." } else { "Pushed." }.into()),
            Err(e) if committed => Err(format!("Committed, but the push failed: {e}")),
            Err(e) => Err(e),
        }
    }

    pub fn stage_file(&self, file_path: &str) -> Result<(), String> {
        let arg = safe_rel_path(file_path)?;
        self.git(&["add", "-A", "--", &arg]).map(|_| ())
    }

    pub fn unstage_file(&self, file_path: &str) -> Result<(), String> {
        let arg = safe_rel_path(file_path)?;
        if self.git(&["rev-parse", "--verify", "HEAD"]).is_ok() {
            self.git(&["restore", "--staged", "--", &arg]).map(|_| ())
        } else {
            // Unborn branch: there is no HEAD to restore from.
            self.git(&["rm", "--cached", "--ignore-unmatch", "--", &arg]).map(|_| ())
        }
    }

    pub fn stage_all(&self) -> Result<(), String> {
        self.git(&["add", "-A"]).map(|_| ())
    }

    pub fn unstage_all(&self) -> Result<(), String> {
        if self.git(&["rev-parse", "--verify", "HEAD"]).is_ok() {
            self.git(&["restore", "--staged", "--", "."]).map(|_| ())
        } else {
            self.git(&["rm", "--cached", "-r", "--ignore-unmatch", "--", "."]).map(|_| ())
        }
    }

    /// Throws away every change to one file (staged and unstaged). Pass old_path for a rename so both sides restore.
    pub fn discard_file(&self, file_path: &str, old_path: Option<&str>) -> Result<(), String> {
        let rel = safe_rel_path(file_path)?;
        if let Some(old) = old_path.filter(|o| !o.is_empty() && *o != rel) {
            let old_rel = safe_rel_path(old)?;
            self.restore_or_remove(&old_rel)?;
        }
        self.restore_or_remove(&rel)
    }

    fn restore_or_remove(&self, rel: &str) -> Result<(), String> {
        let in_head = self
            .git(&["ls-tree", "--name-only", "HEAD", "--", rel])
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
        if in_head {
            return self.git(&["restore", "--source=HEAD", "--staged", "--worktree", "--", rel]).map(|_| ());
        }
        if self.git(&["ls-files", "--error-unmatch", "--", rel]).is_ok() {
            // Staged new file: drop it from the index and the working tree.
            return self.git(&["rm", "-f", "--", rel]).map(|_| ());
        }
        match std::fs::remove_file(self.root.join(rel)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("Could not delete {rel}: {e}")),
        }
    }

    pub fn conflicts(&self) -> Vec<String> {
        self.git(&["diff", "--name-only", "--diff-filter=U"])
            .map(|raw| raw.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect())
            .unwrap_or_default()
    }

    pub fn merging(&self) -> bool {
        self.git(&["rev-parse", "--verify", "-q", "MERGE_HEAD"]).is_ok()
    }

    pub fn stash_count(&self) -> usize {
        self.git(&["stash", "list"]).map(|raw| raw.lines().count()).unwrap_or(0)
    }

    pub fn merge(&self, branch: &str) -> Result<String, String> {
        let branch = branch.trim();
        if branch.is_empty() || branch.starts_with('-') {
            return Err("Choose a branch to merge.".into());
        }
        if branch == self.current_branch() {
            return Err("That branch is already checked out.".into());
        }
        if self.current_branch() == "HEAD" {
            return Err("Switch to a branch before merging.".into());
        }
        if !self.git(&["status", "--porcelain"])?.trim().is_empty() {
            return Err("Commit or stash your changes before merging.".into());
        }
        match self.git(&["merge", "--no-ff", "--no-edit", branch]) {
            Ok(_) => Ok(format!("Merged {branch}.")),
            Err(e) => {
                let conflicts = self.conflicts();
                if conflicts.is_empty() {
                    Err(e)
                } else {
                    Err(format!(
                        "Merge conflicts in: {}. Resolve them, stage the files, then finish or abort the merge.",
                        conflicts.join(", ")
                    ))
                }
            }
        }
    }

    pub fn merge_continue(&self) -> Result<String, String> {
        if !self.merging() {
            return Err("No merge is in progress.".into());
        }
        if !self.conflicts().is_empty() {
            return Err("Resolve and stage the conflicting files first.".into());
        }
        self.git(&["commit", "--no-edit"]).map(|_| "Merge completed.".into())
    }

    pub fn merge_abort(&self) -> Result<String, String> {
        if !self.merging() {
            return Err("No merge is in progress.".into());
        }
        self.git(&["merge", "--abort"]).map(|_| "Merge aborted.".into())
    }

    pub fn stash_push(&self) -> Result<String, String> {
        if self.git(&["status", "--porcelain"])?.trim().is_empty() {
            return Err("No changes to stash.".into());
        }
        self.git(&["stash", "push", "--include-untracked", "-m", "Kelmis stash"]).map(|_| "Changes stashed.".into())
    }

    pub fn stash_pop(&self) -> Result<String, String> {
        if self.stash_count() == 0 {
            return Err("No stash to pop.".into());
        }
        match self.git(&["stash", "pop"]) {
            Ok(_) => Ok("Stash restored.".into()),
            Err(e) => {
                let conflicts = self.conflicts();
                if conflicts.is_empty() {
                    Err(e)
                } else {
                    // git keeps the stash when pop conflicts, so the work is not lost.
                    Err(format!(
                        "Stash conflicts in: {}. Resolve and stage them, then drop the stash.",
                        conflicts.join(", ")
                    ))
                }
            }
        }
    }
}

fn safe_rel_path(file_path: &str) -> Result<String, String> {
    let path = Path::new(file_path);
    let invalid = file_path.trim().is_empty()
        || file_path.contains('\0')
        || path.is_absolute()
        || path.components().any(|c| !matches!(c, Component::Normal(_)));
    if invalid {
        return Err("Invalid file path.".into());
    }
    Ok(file_path.to_string())
}

/// Reads `git status --porcelain=v1 -z` into path -> (has staged changes, has unstaged changes).
fn parse_worktree_status(raw: &str) -> HashMap<String, (bool, bool)> {
    let mut out = HashMap::new();
    let mut parts = raw.split('\0');
    while let Some(entry) = parts.next() {
        if entry.len() < 4 {
            continue;
        }
        let bytes = entry.as_bytes();
        let x = bytes[0] as char;
        let y = bytes[1] as char;
        let path = &entry[3..];
        // Rename/copy entries carry the source path in the next NUL field.
        if matches!(x, 'R' | 'C') || matches!(y, 'R' | 'C') {
            let _ = parts.next();
        }
        if x == '!' || y == '!' {
            continue;
        }
        if x == '?' && y == '?' {
            out.insert(path.to_string(), (false, true));
            continue;
        }
        out.insert(path.to_string(), (x != ' ', y != ' '));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_log_records_and_rejects_bad_shas() {
        let raw = format!("{}\u{1f}Ada\u{1f}ada@example.com\u{1f}2026-12-28T10:00:00+00:00\u{1f}Add feature\u{1e}\n{}\u{1f}Bob\u{1f}bob@example.com\u{1f}2026-12-27T09:00:00+00:00\u{1f}Fix bug\u{1e}\n", "a".repeat(40), "b".repeat(40));
        let commits = parse_git_log(&raw);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].author, "Ada");
        assert_eq!(commits[0].subject, "Add feature");
        assert_eq!(commits[1].subject, "Fix bug");
        assert!(is_valid_commit_sha("abc1234"));
        assert!(is_valid_commit_sha(&"a".repeat(64)), "SHA-256 repos use 64-char commit ids");
        assert!(!is_valid_commit_sha(&"a".repeat(65)));
        assert!(!is_valid_commit_sha("abc1234; rm -rf /"));
        assert!(!is_valid_commit_sha("HEAD~1"));
        assert!(parse_git_log("garbage").is_empty());
    }

    #[test]
    fn parses_unified_diff_with_hunks_and_line_numbers() {
        let diff = r#"diff --git a/src/app.rs b/src/app.rs
index 1111111..2222222 100644
--- a/src/app.rs
+++ b/src/app.rs
@@ -1,4 +1,5 @@ fn main()
 fn main() {
-    println!("old");
+    println!("new");
+    println!("extra");
 }
diff --git a/old.txt b/old.txt
deleted file mode 100644
--- a/old.txt
+++ /dev/null
@@ -1,2 +0,0 @@
-one
-two
diff --git a/a.txt b/b.txt
similarity index 100%
rename from a.txt
rename to b.txt
diff --git a/logo.png b/logo.png
new file mode 100644
Binary files /dev/null and b/logo.png differ
"#;
        let files = parse_unified_diff(diff);
        assert_eq!(files.len(), 4);
        let app = &files[0];
        assert_eq!(app.path(), "src/app.rs");
        assert_eq!(app.status, "modified");
        assert_eq!(app.hunks.len(), 1);
        let h = &app.hunks[0];
        assert_eq!((h.old_start, h.old_count, h.new_start, h.new_count), (1, 4, 1, 5));
        assert_eq!(h.lines[0].kind, DiffLineType::Context);
        assert_eq!((h.lines[0].old_line, h.lines[0].new_line), (Some(1), Some(1)));
        assert_eq!(h.lines[1].kind, DiffLineType::Removed);
        assert_eq!(h.lines[1].old_line, Some(2));
        assert_eq!(h.lines[2].kind, DiffLineType::Added);
        assert_eq!(h.lines[2].new_line, Some(2));
        assert_eq!(h.lines[3].new_line, Some(3));
        assert_eq!((app.additions, app.deletions), (2, 1));
        assert_eq!(files[1].status, "deleted");
        assert_eq!(files[1].deletions, 2);
        assert_eq!(files[2].status, "renamed");
        assert_eq!(files[2].old_path, "a.txt");
        assert_eq!(files[2].new_path, "b.txt");
        assert_eq!(files[3].status, "added");
        assert!(files[3].binary);
    }

    #[test]
    fn ai_diff_format_respects_limit() {
        let files = parse_unified_diff("diff --git a/x.txt b/x.txt\n--- a/x.txt\n+++ b/x.txt\n@@ -1 +1 @@\n-old\n+new\n");
        let text = format_diff_for_ai(&files, 28_000);
        assert!(text.contains("FILE x.txt (modified, +1 -1)"));
        assert!(text.contains("-old"));
        assert!(text.contains("+new"));
        let long_src = format!("diff --git a/x.txt b/x.txt\n--- a/x.txt\n+++ b/x.txt\n@@ -1 +1 @@\n{}", (1..500).map(|i| format!("+line number {i}\n")).collect::<String>());
        let long = parse_unified_diff(&long_src);
        let truncated = format_diff_for_ai(&long, 200);
        assert!(truncated.len() <= 260);
        assert!(truncated.contains("truncated"));
    }

    #[test]
    fn reads_real_git_repository() {
        let dir = std::env::temp_dir().join(format!("nivora-git-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let run = |args: &[&str]| {
            let out = Command::new("git").arg("-C").arg(&dir).args(args).output().unwrap();
            assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
        };
        run(&["init", "-q"]);
        run(&["config", "user.email", "test@example.com"]);
        run(&["config", "user.name", "Test User"]);
        std::fs::write(dir.join("hello.txt"), "one\ntwo\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "Initial commit"]);
        std::fs::write(dir.join("hello.txt"), "one\nTWO\nthree\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "Update hello"]);

        let svc = GitService::new(&dir);
        assert!(svc.is_repo());
        let log = svc.log(10).unwrap();
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].subject, "Update hello");
        let detail = svc.show(&log[0].sha).unwrap();
        assert_eq!(detail.commit.subject, "Update hello");
        assert_eq!(detail.files.len(), 1);
        assert_eq!(detail.files[0].path(), "hello.txt");
        assert_eq!(detail.files[0].additions, 2);
        assert_eq!(detail.files[0].deletions, 1);
        assert!(svc.show("not-a-sha").is_err());

        std::fs::write(dir.join("hello.txt"), "one\nTWO\nthree\nfour\n").unwrap();
        let working = svc.working_diff().unwrap();
        assert_eq!(working.len(), 1);
        assert_eq!(working[0].additions, 1);

        std::fs::write(dir.join("new.txt"), "x").unwrap();
        assert!(svc.working_diff().unwrap().iter().any(|f| f.status == "untracked"));

        let start = svc.current_branch();
        svc.action("create", "feature/x").unwrap();
        assert_eq!(svc.current_branch(), "feature/x");
        assert!(svc.branches().unwrap().contains(&start));
        assert!(svc.action("switch", "--force").is_err());
        // No remote here: the commit must survive and the error must say so.
        assert!(svc.action("commit_push", "Add new").unwrap_err().starts_with("Committed"));
        assert_eq!(svc.log(10).unwrap().len(), 3);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn checkout_commit_moves_worktree_to_older_state() {
        let dir = std::env::temp_dir().join(format!("nivora-git-checkout-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let run = |args: &[&str]| {
            let out = Command::new("git").arg("-C").arg(&dir).args(args).output().unwrap();
            assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
        };
        run(&["init", "-q"]);
        run(&["config", "user.email", "test@example.com"]);
        run(&["config", "user.name", "Test User"]);
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "first"]);
        let svc = GitService::new(&dir);
        let first = svc.log(10).unwrap()[0].sha.clone();
        std::fs::write(dir.join("a.txt"), "two\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "second"]);

        let message = svc.checkout_commit(&first).unwrap();
        assert!(message.contains("detached HEAD"));
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "one\n");
        assert_eq!(svc.head(), first);
        assert!(svc.checkout_commit("not-a-sha").is_err());
        assert!(svc.checkout_commit(&"f".repeat(40)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_worktree_status_with_renames_and_untracked() {
        let raw = "M  staged.rs\0 M dirty.rs\0?? new file.txt\0R  new.rs\0old.rs\0";
        let parsed = parse_worktree_status(raw);
        assert_eq!(parsed.get("staged.rs"), Some(&(true, false)));
        assert_eq!(parsed.get("dirty.rs"), Some(&(false, true)));
        assert_eq!(parsed.get("new file.txt"), Some(&(false, true)));
        assert_eq!(parsed.get("new.rs"), Some(&(true, false)));
        assert!(parse_worktree_status("").is_empty());
    }

    #[test]
    fn git_stage_discard_merge_and_stash_work() {
        let dir = std::env::temp_dir().join(format!("nivora-git-ops-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let run = |args: &[&str]| {
            let out = Command::new("git").arg("-C").arg(&dir).args(args).output().unwrap();
            assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
        };
        run(&["init", "-q"]);
        run(&["config", "user.email", "test@example.com"]);
        run(&["config", "user.name", "Test User"]);
        std::fs::write(dir.join("a.txt"), "base\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "base"]);

        let svc = GitService::new(&dir);
        std::fs::write(dir.join("a.txt"), "changed\n").unwrap();
        std::fs::write(dir.join("new.txt"), "fresh\n").unwrap();
        let working = svc.working_diff().unwrap();
        let a = working.iter().find(|f| f.path() == "a.txt").unwrap();
        assert!(!a.staged && a.unstaged);
        assert!(working.iter().any(|f| f.path() == "new.txt" && f.status == "untracked"));

        svc.stage_file("a.txt").unwrap();
        let after_stage = svc.working_diff().unwrap();
        let a = after_stage.iter().find(|f| f.path() == "a.txt").unwrap();
        assert!(a.staged && !a.unstaged);
        svc.unstage_file("a.txt").unwrap();
        assert!(!svc.working_diff().unwrap().iter().find(|f| f.path() == "a.txt").unwrap().staged);

        assert!(svc.discard_file("../escape", None).is_err());
        svc.discard_file("a.txt", None).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "base\n");
        svc.discard_file("new.txt", None).unwrap();
        assert!(!dir.join("new.txt").exists());
        assert!(svc.working_diff().unwrap().is_empty());

        // Discarding a staged rename restores the old path and removes the new one in one click.
        run(&["mv", "a.txt", "renamed.txt"]);
        let rename = svc.working_diff().unwrap();
        let renamed = rename.iter().find(|f| f.status == "renamed").unwrap();
        assert_eq!(renamed.old_path, "a.txt");
        svc.discard_file(&renamed.new_path, Some(&renamed.old_path)).unwrap();
        assert!(dir.join("a.txt").exists());
        assert!(!dir.join("renamed.txt").exists());
        assert!(svc.working_diff().unwrap().is_empty());

        // Stash + pop round trip.
        std::fs::write(dir.join("a.txt"), "stash me\n").unwrap();
        svc.stash_push().unwrap();
        assert_eq!(svc.stash_count(), 1);
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "base\n");
        svc.stash_pop().unwrap();
        assert_eq!(svc.stash_count(), 0);
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "stash me\n");
        run(&["checkout", "--", "a.txt"]);

        // Clean merge of a side branch.
        let main = svc.current_branch();
        svc.action("create", "side").unwrap();
        std::fs::write(dir.join("side.txt"), "side\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "side"]);
        svc.action("switch", &main).unwrap();
        svc.merge("side").unwrap();
        assert!(dir.join("side.txt").exists());

        // Conflicting merge leaves conflict markers and can be aborted.
        svc.action("create", "left").unwrap();
        std::fs::write(dir.join("a.txt"), "left\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "left"]);
        svc.action("switch", &main).unwrap();
        std::fs::write(dir.join("a.txt"), "main\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "main edit"]);
        let err = svc.merge("left").unwrap_err();
        assert!(err.contains("conflicts"));
        assert!(svc.merging());
        assert_eq!(svc.conflicts(), vec!["a.txt"]);
        svc.merge_abort().unwrap();
        assert!(!svc.merging());
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "main\n");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn commit_push_commits_only_staged_files() {
        let base = std::env::temp_dir().join(format!("nivora-git-staged-{}", uuid::Uuid::new_v4()));
        let remote = base.join("remote.git");
        let repo = base.join("repo");
        std::fs::create_dir_all(&remote).unwrap();
        std::fs::create_dir_all(&repo).unwrap();
        let run = |dir: &std::path::Path, args: &[&str]| {
            let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
            assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
        };
        run(&remote, &["init", "--bare", "-q"]);
        run(&repo, &["init", "-q"]);
        run(&repo, &["config", "user.email", "test@example.com"]);
        run(&repo, &["config", "user.name", "Test User"]);
        std::fs::write(repo.join("a.txt"), "base\n").unwrap();
        run(&repo, &["add", "."]);
        run(&repo, &["commit", "-q", "-m", "base"]);
        run(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);

        let svc = GitService::new(&repo);
        std::fs::write(repo.join("a.txt"), "changed\n").unwrap();
        std::fs::write(repo.join("b.txt"), "untracked\n").unwrap();
        svc.stage_file("a.txt").unwrap();
        svc.commit_and_push("update a").unwrap();

        let committed = svc.git(&["show", "--name-only", "--format=", "HEAD"]).unwrap();
        assert_eq!(committed.trim(), "a.txt");
        let status = svc.git(&["status", "--porcelain"]).unwrap();
        assert!(status.contains("?? b.txt"));
        assert_eq!(std::fs::read_to_string(repo.join("b.txt")).unwrap(), "untracked\n");
        let _ = std::fs::remove_dir_all(&base);
    }
}

