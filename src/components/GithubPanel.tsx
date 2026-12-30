import { useCallback, useEffect, useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { AlertTriangle, CheckCircle2, ExternalLink, GitPullRequest, KeyRound, Loader2, RefreshCw, Save } from "lucide-react";
import { api, errorMessage, type GithubAuthStatus, type GithubOverview } from "../lib/api";
import { useApp } from "../lib/ctx";

type SubTab = "prs" | "issues" | "ci";

function timeAgo(iso: string): string {
  const then = Date.parse(iso);
  if (Number.isNaN(then)) return "";
  const mins = Math.max(0, Math.round((Date.now() - then) / 60000));
  if (mins < 60) return `${mins}m ago`;
  const hours = Math.round(mins / 60);
  if (hours < 24) return `${hours}h ago`;
  return `${Math.round(hours / 24)}d ago`;
}

function ciLabel(state: string): { text: string; cls: string } {
  if (state === "success") return { text: "CI passing", cls: "green" };
  if (state === "failure") return { text: "CI failing", cls: "red" };
  if (state === "pending") return { text: "CI running", cls: "yellow" };
  return { text: "No CI checks", cls: "" };
}

function reviewLabel(state: string): { text: string; cls: string } | null {
  if (state === "approved") return { text: "approved", cls: "green" };
  if (state === "changes_requested") return { text: "changes requested", cls: "red" };
  return null;
}

export function GithubPanel({
  projectId,
  onOverview,
}: {
  projectId: string;
  onOverview?: (overview: GithubOverview | null) => void;
}) {
  const app = useApp();
  const [auth, setAuth] = useState<GithubAuthStatus | null>(null);
  const [tokenDraft, setTokenDraft] = useState("");
  const [showTokenForm, setShowTokenForm] = useState(false);
  const [overview, setOverview] = useState<GithubOverview | null>(null);
  const [subTab, setSubTab] = useState<SubTab>("prs");
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const onOverviewRef = useRef(onOverview);
  onOverviewRef.current = onOverview;

  const connected = auth?.connected ?? false;

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const next = await api.githubOverview(projectId);
      setOverview(next);
      onOverviewRef.current?.(next);
    } catch (e) {
      setOverview(null);
      onOverviewRef.current?.(null);
      setError(errorMessage(e));
    } finally {
      setLoading(false);
    }
  }, [projectId]);

  useEffect(() => {
    let cancelled = false;
    setOverview(null);
    setError(null);
    api
      .githubTokenStatus()
      .then((status) => {
        if (cancelled) return;
        setAuth(status);
        setShowTokenForm(!status.connected);
        if (status.connected) void load();
      })
      .catch((e) => {
        if (!cancelled) {
          setAuth({ connected: false, login: "" });
          setShowTokenForm(true);
          setError(errorMessage(e));
        }
      });
    return () => {
      cancelled = true;
    };
  }, [projectId, load]);

  const saveToken = async () => {
    if (!tokenDraft.trim()) {
      setError("Enter a GitHub token first.");
      return;
    }
    setSaving(true);
    setError(null);
    try {
      const login = await api.githubSetToken(tokenDraft.trim());
      setTokenDraft("");
      setAuth({ connected: true, login });
      setShowTokenForm(false);
      app.toast(`GitHub connected as @${login}`, "success");
      await load();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setSaving(false);
    }
  };

  const clearToken = async () => {
    const ok = await app.confirm({
      title: "Remove GitHub token?",
      message: "The stored token will be deleted from the system keyring.",
      confirmLabel: "Remove token",
      danger: true,
    });
    if (!ok) return;
    try {
      await api.githubClearToken();
      setAuth({ connected: false, login: "" });
      setOverview(null);
      onOverviewRef.current?.(null);
      setShowTokenForm(true);
      app.toast("GitHub token removed.", "info");
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  const open = (url: string) => void openUrl(url).catch((e) => app.toast(errorMessage(e), "error"));

  return (
    <div className="github-panel">
      <div className="github-toolbar">
        {overview ? (
          <span className="badge mono grow truncate" title={`${overview.owner}/${overview.repo}`}>
            {overview.owner}/{overview.repo}
          </span>
        ) : (
          <span className="small muted grow">GitHub</span>
        )}
        {connected && auth?.login && <span className="small muted truncate" title={`Signed in as ${auth.login}`}>@{auth.login}</span>}
        <button
          type="button"
          className="btn ghost sm"
          disabled={loading || !connected}
          onClick={() => void load()}
          title="Refresh GitHub data"
        >
          <RefreshCw size={12} className={loading ? "spin" : ""} /> Refresh
        </button>
      </div>

      {auth === null && (
        <div className="small muted" style={{ padding: 14 }}>
          <Loader2 size={13} className="spin" /> Checking keyring…
        </div>
      )}

      {auth?.connected === false && !showTokenForm && (
        <div style={{ padding: 14 }}>
          <button type="button" className="btn sm" onClick={() => setShowTokenForm(true)}>
            <KeyRound size={12} /> Connect GitHub
          </button>
        </div>
      )}

      {(showTokenForm || (auth?.connected === false && !overview)) && (
        <div className="github-token-form">
          <div className="small muted">
            Paste a GitHub fine-grained personal access token (Pull requests, Issues and Checks: read). It is verified with GitHub and stored in the system keyring, never in the database.
          </div>
          <input
            className="input sm mono"
            type="password"
            placeholder="github_pat_…"
            value={tokenDraft}
            onChange={(e) => setTokenDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void saveToken();
            }}
            autoFocus
          />
          <div className="row">
            <button type="button" className="btn sm primary grow" disabled={saving || !tokenDraft.trim()} onClick={() => void saveToken()}>
              {saving ? <Loader2 size={12} className="spin" /> : <Save size={12} />} Save token
            </button>
            {connected && (
              <button type="button" className="btn sm" onClick={() => setShowTokenForm(false)}>
                Cancel
              </button>
            )}
          </div>
        </div>
      )}

      {error && (
        <div className="banner error small" style={{ margin: 10 }}>
          <AlertTriangle size={13} />
          <span className="grow">{error}</span>
        </div>
      )}

      {overview && (
        <div className="github-body">
          <div className="github-repo-head">
            <button type="button" className="btn ghost sm" onClick={() => open(`https://github.com/${overview.owner}/${overview.repo}`)}>
              Repo <ExternalLink size={11} />
            </button>
            <button type="button" className="btn ghost sm" onClick={() => open(`https://github.com/${overview.owner}/${overview.repo}/pulls`)}>
              Pulls <ExternalLink size={11} />
            </button>
            <button type="button" className="btn ghost sm" onClick={() => open(`https://github.com/${overview.owner}/${overview.repo}/issues`)}>
              Issues <ExternalLink size={11} />
            </button>
          </div>

          <div className="github-subtabs" role="tablist" aria-label="GitHub sections">
            <button type="button" role="tab" aria-selected={subTab === "prs"} className={subTab === "prs" ? "active" : ""} onClick={() => setSubTab("prs")}>
              PRs <span className="badge">{overview.prs.length}</span>
            </button>
            <button type="button" role="tab" aria-selected={subTab === "issues"} className={subTab === "issues" ? "active" : ""} onClick={() => setSubTab("issues")}>
              Issues <span className="badge">{overview.issues.length}</span>
            </button>
            <button type="button" role="tab" aria-selected={subTab === "ci"} className={subTab === "ci" ? "active" : ""} onClick={() => setSubTab("ci")}>
              CI <span className={`ci-dot ${overview.ci_state}`} /> <span className="badge">{overview.checks.length}</span>
            </button>
          </div>

          {subTab === "prs" && (
            <div>
              {overview.prs.length === 0 && <div className="small muted github-empty">No open pull requests.</div>}
              {overview.prs.map((pr) => {
                const review = reviewLabel(pr.review_state);
                return (
                  <button key={pr.number} type="button" className="github-row github-link" onClick={() => open(pr.url)} title={pr.title}>
                    <GitPullRequest size={13} style={{ color: "var(--accent-2)", flex: "0 0 auto" }} />
                    <span className="truncate grow">
                      <span className="mono">#{pr.number}</span> {pr.title}
                    </span>
                    {pr.draft && <span className="badge">draft</span>}
                    {review && <span className={`badge ${review.cls}`}>{review.text}</span>}
                    <span className="small muted github-time">{timeAgo(pr.updated_at)}</span>
                  </button>
                );
              })}
            </div>
          )}

          {subTab === "issues" && (
            <div>
              {overview.issues.length === 0 && <div className="small muted github-empty">No open issues.</div>}
              {overview.issues.map((issue) => (
                <button key={issue.number} type="button" className="github-row github-link" onClick={() => open(issue.url)} title={issue.title}>
                  <span className="truncate grow">
                    <span className="mono">#{issue.number}</span> {issue.title}
                  </span>
                  {issue.labels.slice(0, 2).map((l) => (
                    <span key={l} className="badge purple">{l}</span>
                  ))}
                  <span className="small muted github-time">{timeAgo(issue.updated_at)}</span>
                </button>
              ))}
            </div>
          )}

          {subTab === "ci" && (
            <div>
              {(() => {
                const ci = ciLabel(overview.ci_state);
                return (
                  <div className="github-row">
                    <span className={`badge ${ci.cls}`}>
                      {overview.ci_state === "success" ? <CheckCircle2 size={11} /> : overview.ci_state === "failure" ? <AlertTriangle size={11} /> : null} {ci.text}
                    </span>
                    <span className="small muted grow truncate">{overview.branch}</span>
                  </div>
                );
              })()}
              {overview.checks.length === 0 && (
                <div className="small muted github-empty">No CI checks reported for {overview.branch || "this branch"}.</div>
              )}
              {overview.checks.map((c, i) => (
                <button key={`${c.name}-${i}`} type="button" className="github-row github-link" onClick={() => c.url && open(c.url)} title={c.url}>
                  <span className="truncate grow">{c.name}</span>
                  <span className={`badge ${c.conclusion === "success" ? "green" : ["failure", "cancelled", "timed_out"].includes(c.conclusion) ? "red" : "yellow"}`}>
                    {c.conclusion || c.status}
                  </span>
                </button>
              ))}
            </div>
          )}
        </div>
      )}

      {connected && (
        <div className="github-footer">
          <button type="button" className="btn ghost sm" onClick={() => setShowTokenForm((v) => !v)}>
            <KeyRound size={12} /> Change token
          </button>
          <button type="button" className="btn ghost sm" onClick={() => void clearToken()}>
            Remove token
          </button>
        </div>
      )}
    </div>
  );
}
