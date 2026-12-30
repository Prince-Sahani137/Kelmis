//! Small GitHub REST client for the Git page: open pull requests, issues and CI checks.
//! The token lives in the OS keyring and is only sent to api.github.com.
use crate::git::GitService;
use reqwest::Client;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

#[derive(Clone, Debug, Serialize)]
pub struct GithubPr {
    pub number: u64,
    pub title: String,
    pub author: String,
    pub state: String,
    pub draft: bool,
    pub review_state: String,
    pub url: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct GithubIssue {
    pub number: u64,
    pub title: String,
    pub author: String,
    pub state: String,
    pub labels: Vec<String>,
    pub comments: u64,
    pub url: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct GithubCheck {
    pub name: String,
    pub status: String,
    pub conclusion: String,
    pub url: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct GithubOverview {
    pub owner: String,
    pub repo: String,
    pub branch: String,
    pub prs: Vec<GithubPr>,
    pub issues: Vec<GithubIssue>,
    pub checks: Vec<GithubCheck>,
    pub ci_state: String,
}

/// Accepts HTTPS and SSH GitHub remotes: https://github.com/o/r(.git), git@github.com:o/r(.git), ssh://git@github.com/o/r
pub fn parse_github_remote(remote: &str) -> Option<(String, String)> {
    let trimmed = remote.trim().trim_end_matches('/');
    let s = trimmed.strip_suffix(".git").unwrap_or(trimmed);
    let path = if let Some(rest) = s.strip_prefix("git@github.com:") {
        rest
    } else {
        let idx = s.find("github.com/")?;
        let prefix = &s[..idx];
        if !(prefix.is_empty() || prefix.ends_with('@') || prefix.ends_with('/') || prefix.ends_with("://")) {
            return None;
        }
        &s[idx + "github.com/".len()..]
    };
    let mut parts = path.split('/');
    let owner = parts.next()?;
    let repo = parts.next()?;
    if parts.next().is_some() || owner.is_empty() || repo.is_empty() {
        return None;
    }
    let owner_ok = owner.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let repo_ok = repo.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !owner_ok || !repo_ok {
        return None;
    }
    Some((owner.to_string(), repo.to_string()))
}

fn encode_path(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn login(v: &Value) -> String {
    v.get("user").and_then(|u| u.get("login")).and_then(Value::as_str).unwrap_or("ghost").to_string()
}

pub fn ci_state(checks: &[GithubCheck]) -> String {
    if checks.is_empty() {
        return "none".into();
    }
    if checks.iter().any(|c| c.status != "completed") {
        return "pending".into();
    }
    let bad = checks.iter().any(|c| matches!(c.conclusion.as_str(), "failure" | "timed_out" | "cancelled" | "action_required" | "startup_failure"));
    if bad { "failure".into() } else { "success".into() }
}

fn parse_next_link(header: &str) -> Option<String> {
    for part in header.split(',') {
        let part = part.trim();
        if !part.contains("rel=\"next\"") {
            continue;
        }
        let start = part.find('<')? + 1;
        let end = part[start..].find('>')? + start;
        let url = &part[start..end];
        // Never follow a pagination link off GitHub's API host.
        if url.starts_with("https://api.github.com/") {
            return Some(url.to_string());
        }
    }
    None
}

async fn get_json_page(client: &Client, token: &str, url: &str) -> Result<(Value, Option<String>), String> {
    let res = client
        .get(url)
        .header("Authorization", format!("Bearer {token}"))
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header("User-Agent", "Kelmis")
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| format!("GitHub request failed: {e}"))?;
    let status = res.status();
    let next = res
        .headers()
        .get("link")
        .and_then(|v| v.to_str().ok())
        .and_then(parse_next_link);
    let body = res.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(match status.as_u16() {
            401 => "GitHub token is invalid or expired.".into(),
            403 if body.contains("rate limit") => "GitHub API rate limit reached. Try again later.".into(),
            403 => "GitHub denied access to this repository.".into(),
            404 => "GitHub repository not found, or the token cannot see it.".into(),
            code => format!("GitHub returned HTTP {code}: {}", body.chars().take(160).collect::<String>()),
        });
    }
    let value = serde_json::from_str(&body).map_err(|e| format!("Could not read GitHub response: {e}"))?;
    Ok((value, next))
}

async fn get_json(client: &Client, token: &str, url: &str) -> Result<Value, String> {
    get_json_page(client, token, url).await.map(|(value, _)| value)
}

/// Follows GitHub `Link: rel="next"` headers for list endpoints, up to `max_pages` pages.
async fn get_json_paginated(client: &Client, token: &str, url: &str, max_pages: usize) -> Result<Value, String> {
    let mut items: Vec<Value> = Vec::new();
    let mut next = Some(url.to_string());
    let mut page = 0;
    while let Some(page_url) = next {
        page += 1;
        let (value, link) = get_json_page(client, token, &page_url).await?;
        let Some(arr) = value.as_array() else {
            return Ok(value);
        };
        items.extend(arr.iter().cloned());
        next = if page < max_pages { link } else { None };
    }
    Ok(Value::Array(items))
}

fn parse_prs(raw: &Value) -> Vec<GithubPr> {
    raw.as_array()
        .into_iter()
        .flatten()
        .map(|p| GithubPr {
            number: p.get("number").and_then(Value::as_u64).unwrap_or(0),
            title: text(p, "title"),
            author: login(p),
            state: text(p, "state"),
            draft: p.get("draft").and_then(Value::as_bool).unwrap_or(false),
            review_state: String::new(),
            url: text(p, "html_url"),
            updated_at: text(p, "updated_at"),
        })
        .collect()
}

fn parse_issues(raw: &Value) -> Vec<GithubIssue> {
    raw.as_array()
        .into_iter()
        .flatten()
        .filter(|i| i.get("pull_request").is_none())
        .map(|i| GithubIssue {
            number: i.get("number").and_then(Value::as_u64).unwrap_or(0),
            title: text(i, "title"),
            author: login(i),
            state: text(i, "state"),
            labels: i
                .get("labels")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|l| l.get("name").and_then(Value::as_str).map(String::from))
                .collect(),
            comments: i.get("comments").and_then(Value::as_u64).unwrap_or(0),
            url: text(i, "html_url"),
            updated_at: text(i, "updated_at"),
        })
        .collect()
}

fn parse_checks(raw: &Value) -> Vec<GithubCheck> {
    raw.get("check_runs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|c| GithubCheck {
            name: text(c, "name"),
            status: text(c, "status"),
            conclusion: text(c, "conclusion"),
            url: text(c, "html_url"),
        })
        .collect()
}

/// Picks the latest non-comment review per reviewer: any outstanding change request wins, then approval.
fn parse_review_state(raw: &Value) -> String {
    let mut latest: HashMap<String, String> = HashMap::new();
    for review in raw.as_array().into_iter().flatten() {
        let state = text(review, "state");
        if matches!(state.as_str(), "" | "COMMENTED" | "PENDING") {
            continue;
        }
        let user = review
            .get("user")
            .and_then(|u| u.get("login"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        latest.insert(user, state);
    }
    if latest.values().any(|s| s == "CHANGES_REQUESTED") {
        "changes_requested".into()
    } else if latest.values().any(|s| s == "APPROVED") {
        "approved".into()
    } else {
        String::new()
    }
}

/// Calls GET /user to make sure a pasted token is valid, and returns the login name.
pub async fn verify_token(client: &Client, token: &str) -> Result<String, String> {
    let user = get_json(client, token, "https://api.github.com/user").await?;
    let login = text(&user, "login");
    if login.is_empty() {
        return Err("GitHub returned no user for this token.".into());
    }
    Ok(login)
}

fn parse_statuses(raw: &Value) -> Vec<GithubCheck> {
    raw.get("statuses")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|s| {
            let state = text(s, "state");
            GithubCheck {
                name: text(s, "context"),
                status: if state == "pending" { "in_progress".into() } else { "completed".into() },
                conclusion: match state.as_str() {
                    "success" => "success".into(),
                    "failure" | "error" => "failure".into(),
                    _ => String::new(),
                },
                url: text(s, "target_url"),
            }
        })
        .collect()
}

pub async fn fetch_overview(client: &Client, root: &Path, token: &str) -> Result<GithubOverview, String> {
    let svc = GitService::new(root);
    let remote = svc
        .git(&["remote", "get-url", "origin"])
        .map_err(|_| "This repository has no 'origin' remote.".to_string())?;
    let (owner, repo) = parse_github_remote(&remote).ok_or("The origin remote is not a GitHub repository.")?;
    let branch = svc.current_branch();
    let api = "https://api.github.com";
    let prs_raw = get_json_paginated(
        client,
        token,
        &format!("{api}/repos/{owner}/{repo}/pulls?state=open&per_page=100&sort=updated&direction=desc"),
        3,
    )
    .await?;
    let issues_raw = get_json_paginated(
        client,
        token,
        &format!("{api}/repos/{owner}/{repo}/issues?state=open&per_page=100&sort=updated&direction=desc"),
        3,
    )
    .await?;
    let checks = if !branch.is_empty() && branch != "HEAD" {
        let encoded = encode_path(&branch);
        // Check runs cover GitHub Actions; commit statuses cover older CI integrations.
        let runs = get_json(client, token, &format!("{api}/repos/{owner}/{repo}/commits/{encoded}/check-runs?per_page=100"))
            .await
            .map(|raw| parse_checks(&raw))
            .unwrap_or_default();
        let statuses = get_json(client, token, &format!("{api}/repos/{owner}/{repo}/commits/{encoded}/status?per_page=100"))
            .await
            .map(|raw| parse_statuses(&raw))
            .unwrap_or_default();
        let mut all = runs;
        all.extend(statuses);
        all
    } else {
        Vec::new()
    };
    let state = ci_state(&checks);
    let mut prs = parse_prs(&prs_raw);
    // Review decisions need one extra call per PR; cap it so large repos stay fast.
    let review_urls: Vec<String> = prs
        .iter()
        .take(10)
        .map(|pr| format!("{api}/repos/{owner}/{repo}/pulls/{}/reviews?per_page=100", pr.number))
        .collect();
    let review_futs = review_urls.iter().map(|url| {
        let client = client.clone();
        let token = token.to_string();
        async move {
            get_json(&client, &token, url)
                .await
                .map(|raw| parse_review_state(&raw))
                .unwrap_or_default()
        }
    });
    for (pr, review_state) in prs.iter_mut().zip(futures_util::future::join_all(review_futs).await) {
        pr.review_state = review_state;
    }
    Ok(GithubOverview {
        owner,
        repo,
        branch,
        prs,
        issues: parse_issues(&issues_raw),
        checks,
        ci_state: state,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_remotes() {
        assert_eq!(parse_github_remote("https://github.com/Prince-Sahani137/Kelmis.git"), Some(("Prince-Sahani137".into(), "Kelmis".into())));
        assert_eq!(parse_github_remote("git@github.com:owner/repo.git"), Some(("owner".into(), "repo".into())));
        assert_eq!(parse_github_remote("ssh://git@github.com/owner/repo/"), Some(("owner".into(), "repo".into())));
        assert_eq!(parse_github_remote("https://gitlab.com/owner/repo.git"), None);
        assert_eq!(parse_github_remote("https://evilgithub.com/owner/repo"), None);
        assert_eq!(parse_github_remote("https://github.com/owner"), None);
    }

    #[test]
    fn summarizes_ci_state() {
        let check = |status: &str, conclusion: &str| GithubCheck { name: "ci".into(), status: status.into(), conclusion: conclusion.into(), url: String::new() };
        assert_eq!(ci_state(&[]), "none");
        assert_eq!(ci_state(&[check("in_progress", "")]), "pending");
        assert_eq!(ci_state(&[check("completed", "success")]), "success");
        assert_eq!(ci_state(&[check("completed", "failure")]), "failure");
    }

    #[test]
    fn parses_pagination_next_links() {
        let header = r#"<https://api.github.com/repos/o/r/pulls?page=2>; rel="next", <https://api.github.com/repos/o/r/pulls?page=5>; rel="last""#;
        assert_eq!(parse_next_link(header).as_deref(), Some("https://api.github.com/repos/o/r/pulls?page=2"));
        assert_eq!(parse_next_link(r#"<https://evil.example/x>; rel="next""#), None);
        assert_eq!(parse_next_link(r#"<https://api.github.com/x>; rel="prev""#), None);
        assert_eq!(parse_next_link(""), None);
    }

    #[test]
    fn parses_review_states() {
        let raw = serde_json::json!([
            { "user": { "login": "a" }, "state": "APPROVED" },
            { "user": { "login": "b" }, "state": "CHANGES_REQUESTED" },
            { "user": { "login": "c" }, "state": "COMMENTED" },
            { "user": { "login": "b" }, "state": "APPROVED" }
        ]);
        assert_eq!(parse_review_state(&raw), "approved");
        let raw = serde_json::json!([
            { "user": { "login": "a" }, "state": "APPROVED" },
            { "user": { "login": "b" }, "state": "CHANGES_REQUESTED" }
        ]);
        assert_eq!(parse_review_state(&raw), "changes_requested");
        assert_eq!(parse_review_state(&serde_json::json!([])), "");
    }

    #[test]
    fn parses_legacy_commit_statuses() {
        let raw = serde_json::json!({ "statuses": [
            { "context": "ci/build", "state": "success", "target_url": "https://example.com/1" },
            { "context": "ci/lint", "state": "pending", "target_url": "" },
            { "context": "ci/old", "state": "error", "target_url": "" }
        ]});
        let parsed = parse_statuses(&raw);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].name, "ci/build");
        assert_eq!((parsed[0].status.as_str(), parsed[0].conclusion.as_str()), ("completed", "success"));
        assert_eq!((parsed[1].status.as_str(), parsed[1].conclusion.as_str()), ("in_progress", ""));
        assert_eq!((parsed[2].status.as_str(), parsed[2].conclusion.as_str()), ("completed", "failure"));
        assert_eq!(ci_state(&parsed), "pending");
        assert_eq!(ci_state(&parsed[..1]), "success");
    }
}
