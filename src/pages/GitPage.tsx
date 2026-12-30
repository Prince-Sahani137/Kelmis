import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  BookOpen,
  GitBranch,
  GitPullRequest,
  History,
  Loader2,
  PanelLeftClose,
  PanelLeftOpen,
  PanelRightClose,
  PanelRightOpen,
  RefreshCw,
  Search,
  Send,
  Sparkles,
  Square,
} from "lucide-react";
import {
  api,
  errorMessage,
  newRequestId,
  type AiDelta,
  type AiDone,
  type AiError,
  type CommitDetail,
  type DiffFile,
  type GitCommit,
  type GitInfo,
  type GithubOverview,
} from "../lib/api";
import { useApp } from "../lib/ctx";
import { useModelSelection } from "../lib/useModelSelection";
import { formatCommitDate, shortSha } from "../lib/format";
import { GitActions } from "../components/GitActions";
import { GithubPanel } from "../components/GithubPanel";
import { DiffView } from "../components/DiffView";
import { Markdown } from "../components/Markdown";
import { ModelPicker } from "../components/ModelPicker";

type Selection = { kind: "working" } | { kind: "commit"; sha: string };

type AiMode = "review" | "explain" | "ask";

interface AiState {
  requestId: string;
  content: string;
  running: boolean;
  error: string | null;
  mode: AiMode;
}

const SYSTEM_PROMPTS: Record<AiMode, string> = {
  review:
    "You are a senior code reviewer. Review the provided git diff carefully. Identify bugs, security issues, regressions, edge cases and missing tests. Be specific: cite file paths and line numbers. Group findings by severity (Critical, Warning, Suggestion) and keep the review concise. Use Markdown.",
  explain:
    "You are a patient senior engineer. Explain what the provided git change does, why it was likely made, how the pieces fit together, and what reviewers should watch out for. Use clear Markdown with short sections.",
  ask:
    "You are a senior engineer answering a question about a git diff. Use the diff as the source of truth, cite file paths and line numbers, and say so when the diff does not contain enough information. Use Markdown.",
};

export function GitPage() {
  const app = useApp();
  const projectId = app.activeProject?.id ?? null;
  const [info, setInfo] = useState<GitInfo | null>(null);
  const [commits, setCommits] = useState<GitCommit[]>([]);
  const [workingFiles, setWorkingFiles] = useState<DiffFile[]>([]);
  const [selected, setSelected] = useState<Selection | null>(null);
  const [detail, setDetail] = useState<CommitDetail | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadingDetail, setLoadingDetail] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [selectedFile, setSelectedFile] = useState<string | null>(null);
  const [selectedHunk, setSelectedHunk] = useState<number | null>(null);
  const [ai, setAi] = useState<AiState | null>(null);
  const [question, setQuestion] = useState("");
  const [rightTab, setRightTab] = useState<"ai" | "github">("ai");
  const [leftOpen, setLeftOpen] = useState(() => localStorage.getItem("kelmis.git.left") !== "0");
  const [rightOpen, setRightOpen] = useState(() => localStorage.getItem("kelmis.git.right") !== "0");
  const setLeft = (open: boolean) => {
    setLeftOpen(open);
    try {
      localStorage.setItem("kelmis.git.left", open ? "1" : "0");
    } catch {
      // storage unavailable
    }
  };
  const setRight = (open: boolean) => {
    setRightOpen(open);
    try {
      localStorage.setItem("kelmis.git.right", open ? "1" : "0");
    } catch {
      // storage unavailable
    }
  };
  const [ghStatus, setGhStatus] = useState<{ state: string; prs: number } | null>(null);
  const [selection, setSelection] = useModelSelection(
    app.providers,
    app.defaultProvider,
    app.defaultModel,
    "kelmis.review.model",
  );

  const aiRef = useRef<AiState | null>(null);
  aiRef.current = ai;
  const activeIdRef = useRef(projectId);
  activeIdRef.current = projectId;
  const aiBodyRef = useRef<HTMLDivElement>(null);

  const loadAll = useCallback(
    async (keepSelection: boolean) => {
      if (!projectId) return;
      setLoading(true);
      setError(null);
      try {
        const gitInfo = await api.gitInfo(projectId);
        setInfo(gitInfo);
        if (!gitInfo.is_repo) {
          setCommits([]);
          setWorkingFiles([]);
          setSelected(null);
          setDetail(null);
          setGhStatus(null);
          return;
        }
        // Badge the GitHub tab with CI + open PR count without waiting for the user to click it.
        void api
          .githubTokenStatus()
          .then((auth) => (auth.connected ? api.githubOverview(projectId) : null))
          .then((o) => {
            if (activeIdRef.current === projectId) setGhStatus(o ? { state: o.ci_state, prs: o.prs.length } : null);
          })
          .catch(() => {
            if (activeIdRef.current === projectId) setGhStatus(null);
          });
        const log = await api.gitLog(projectId, 100);
        setCommits(log);
        const working = await api.gitWorkingDiff(projectId);
        setWorkingFiles(working);
        setSelected((prev) => {
          if (keepSelection && prev) {
            if (prev.kind === "working") return prev;
            if (log.some((c) => c.sha === prev.sha)) return prev;
          }
          if (working.length > 0) return { kind: "working" };
          if (log[0]) return { kind: "commit", sha: log[0].sha };
          return null;
        });
      } catch (e) {
        setError(errorMessage(e));
      } finally {
        setLoading(false);
      }
    },
    [projectId],
  );

  useEffect(() => {
    setSelected(null);
    setDetail(null);
    setSelectedFile(null);
    setSelectedHunk(null);
    setInfo(null);
    setCommits([]);
    setWorkingFiles([]);
    setAi(null);
    setGhStatus(null);
    if (projectId) void loadAll(false);
  }, [projectId, loadAll]);

  useEffect(() => {
    setSelectedFile(null);
    setSelectedHunk(null);
    if (!selected || selected.kind !== "commit" || !projectId) {
      setDetail(null);
      return;
    }
    let cancelled = false;
    setLoadingDetail(true);
    api
      .gitShow(projectId, selected.sha)
      .then((d) => {
        if (!cancelled) setDetail(d);
      })
      .catch((e) => {
        if (!cancelled) setError(errorMessage(e));
      })
      .finally(() => {
        if (!cancelled) setLoadingDetail(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selected, projectId]);

  // AI review streaming events.
  useEffect(() => {
    const unlisteners: Array<() => void> = [];
    let dead = false;
    // StrictMode unmounts before listen() resolves, so late ones hang up right away
    const keep = (off: () => void) => (dead ? off() : void unlisteners.push(off));
    (async () => {
      keep(
        await listen<AiDelta>("ai-delta", (ev) => {
          if (ev.payload.channel !== "review") return;
          const cur = aiRef.current;
          if (!cur || cur.requestId !== ev.payload.request_id) return;
          const next = { ...cur, content: cur.content + ev.payload.delta };
          aiRef.current = next;
          setAi(next);
        }),
      );
      keep(
        await listen<AiDone>("ai-done", (ev) => {
          if (ev.payload.channel !== "review") return;
          const cur = aiRef.current;
          if (!cur || cur.requestId !== ev.payload.request_id) return;
          const next = { ...cur, running: false, content: ev.payload.content };
          aiRef.current = next;
          setAi(next);
        }),
      );
      keep(
        await listen<AiError>("ai-error", (ev) => {
          if (ev.payload.channel !== "review") return;
          const cur = aiRef.current;
          if (!cur || cur.requestId !== ev.payload.request_id) return;
          const next = { ...cur, running: false, error: ev.payload.error };
          aiRef.current = next;
          setAi(next);
        }),
      );
    })();
    return () => {
      unlisteners.forEach((u) => u());
      dead = true;
    };
  }, []);

  useEffect(() => {
    if (aiBodyRef.current) aiBodyRef.current.scrollTop = aiBodyRef.current.scrollHeight;
  }, [ai?.content]);

  const files: DiffFile[] = useMemo(() => {
    if (!selected) return [];
    if (selected.kind === "working") return workingFiles;
    return detail?.files ?? [];
  }, [selected, workingFiles, detail]);

  const runAi = async (mode: AiMode) => {
    if (!projectId || !selected) return;
    if (!selection.providerId || !selection.model) {
      app.toast("Choose a provider and model for AI review first.", "error");
      return;
    }
    if (mode === "ask" && !question.trim()) {
      app.toast("Type a question about the diff first.", "error");
      return;
    }
    const requestId = newRequestId();
    const initial: AiState = { requestId, content: "", running: true, error: null, mode };
    aiRef.current = initial;
    setAi(initial);
    try {
      const sha = selected.kind === "working" ? "WORKING" : selected.sha;
      const context = await api.gitReviewContext(
        projectId,
        sha,
        selectedFile,
        selectedFile ? selectedHunk : null,
      );
      const prompt =
        mode === "ask"
          ? `${context}\n\nQuestion: ${question.trim()}`
          : `${context}\n\nPlease ${mode === "review" ? "review" : "explain"} these changes.`;
      await api.aiComplete({
        request_id: requestId,
        channel: "review",
        provider_id: selection.providerId,
        model: selection.model,
        system: SYSTEM_PROMPTS[mode],
        prompt,
      });
    } catch (e) {
      const cur = aiRef.current;
      if (cur && cur.requestId === requestId) {
        const next = { ...cur, running: false, error: errorMessage(e) };
        aiRef.current = next;
        setAi(next);
      }
    }
  };

  const stopAi = async () => {
    if (!ai) return;
    try {
      await api.stopGeneration(ai.requestId);
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const fileAction = async (kind: "stage" | "unstage" | "discard", file: DiffFile) => {
    if (!projectId || !app.activeProject) return;
    const path = file.new_path || file.old_path;
    if (kind === "discard") {
      const ok = await app.confirm({
        title: file.status === "untracked" ? "Delete untracked file?" : "Discard changes?",
        message:
          file.status === "untracked"
            ? `Delete ${path} permanently? It is not tracked by git.`
            : `Discard all staged and unstaged changes to ${path}? This cannot be undone.`,
        confirmLabel: file.status === "untracked" ? "Delete file" : "Discard changes",
        danger: true,
      });
      if (!ok) return;
    }
    try {
      if (kind === "stage") await api.gitStage(projectId, path);
      else if (kind === "unstage") await api.gitUnstage(projectId, path);
      else await api.gitDiscard(projectId, path, file.old_path && file.old_path !== path ? file.old_path : null);
      app.toast(
        kind === "stage" ? `Staged ${path}` : kind === "unstage" ? `Unstaged ${path}` : `Discarded ${path}`,
        "success",
      );
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
    await loadAll(true);
  };

  const bulkAction = async (kind: "stage" | "unstage") => {
    if (!projectId) return;
    try {
      if (kind === "stage") await api.gitStageAll(projectId);
      else await api.gitUnstageAll(projectId);
      app.toast(kind === "stage" ? "Staged all changes" : "Unstaged all changes", "success");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
    await loadAll(true);
  };

  const handleGithubOverview = useCallback((overview: GithubOverview | null) => {
    setGhStatus(overview ? { state: overview.ci_state, prs: overview.prs.length } : null);
  }, []);

  const continueMerge = async () => {
    if (!projectId) return;
    try {
      app.toast(await api.gitMergeContinue(projectId), "success");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
    await loadAll(true);
  };

  const abortMerge = async () => {
    if (!projectId) return;
    const ok = await app.confirm({
      title: "Abort merge?",
      message: "The in-progress merge and any conflict resolutions will be discarded.",
      confirmLabel: "Abort merge",
      danger: true,
    });
    if (!ok) return;
    try {
      app.toast(await api.gitMergeAbort(projectId), "info");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
    await loadAll(true);
  };

  if (!app.activeProject) {
    return (
      <div className="page">
        <div className="empty-state">
          <GitBranch size={36} style={{ color: "var(--accent)" }} />
          <h3>No workspace selected</h3>
          <p>Add a workspace folder from the top bar to browse its git history, diffs and AI reviews.</p>
        </div>
      </div>
    );
  }

  const selectedLabel = selected
    ? selected.kind === "working"
      ? "Uncommitted changes"
      : `Commit ${shortSha(selected.sha)}`
    : "Nothing selected";

  const stagedFiles = workingFiles.filter((f) => f.staged);
  const unstagedFiles = workingFiles.filter((f) => f.unstaged);
  const workingFileActions = {
    onStage: (path: string) => {
      const file = workingFiles.find((f) => (f.new_path || f.old_path) === path);
      if (file) void fileAction("stage", file);
    },
    onUnstage: (path: string) => {
      const file = workingFiles.find((f) => (f.new_path || f.old_path) === path);
      if (file) void fileAction("unstage", file);
    },
    onDiscard: (file: DiffFile) => void fileAction("discard", file),
  };

  return (
    <div className="page no-pad" style={{ padding: "16px 18px" }}>
      <div className={`git-layout ${leftOpen ? "" : "left-collapsed"} ${rightOpen ? "" : "right-collapsed"}`}>
        {!leftOpen ? (
          <aside className="git-col git-rail">
            <button
              type="button"
              className="git-rail-btn"
              onClick={() => setLeft(true)}
              title="Show history"
              aria-label="Show history"
            >
              <PanelLeftOpen size={15} />
              <span>History</span>
            </button>
          </aside>
        ) : (
        <div className="git-col">
          <div className="git-col-head">
            <History size={15} style={{ color: "var(--accent-2)" }} />
            <span className="grow">History</span>
            {info?.is_repo && <span className="badge cyan">{info.branch || "detached"}</span>}
            <button type="button" className="btn ghost icon sm" onClick={() => void loadAll(true)} title="Refresh">
              <RefreshCw size={14} className={loading ? "spin" : ""} />
            </button>
            <button
              type="button"
              className="btn ghost icon sm"
              onClick={() => setLeft(false)}
              title="Collapse history"
              aria-label="Collapse history"
            >
              <PanelLeftClose size={14} />
            </button>
          </div>
          {info?.is_repo && (
            <GitActions
              projectId={app.activeProject.id}
              branch={info.branch}
              changed={workingFiles.map((f) => f.new_path || f.old_path)}
              staged={workingFiles.filter((f) => f.staged).map((f) => f.new_path || f.old_path)}
              merging={info.merging}
              conflicts={info.conflicts}
              stashCount={info.stash_count}
              onDone={() => loadAll(true)}
            />
          )}
          <div className="git-col-body">
            {loading && commits.length === 0 && <div className="small muted" style={{ padding: 14 }}>Loading…</div>}
            {error && !info?.is_repo && <div className="banner error" style={{ margin: 12 }}>{error}</div>}
            {info && !info.is_repo && (
              <div className="small muted" style={{ padding: 14 }}>
                This workspace is not a git repository. Run <span className="mono">git init</span> in it to see history here.
              </div>
            )}
            {info?.is_repo && (
              <>
                <button
                  type="button"
                  className={`commit-item ${selected?.kind === "working" ? "active" : ""}`}
                  onClick={() => setSelected({ kind: "working" })}
                >
                  <div className="ci-subject">Working changes</div>
                  <div className="ci-meta">
                    {workingFiles.length > 0
                      ? `${workingFiles.length} file${workingFiles.length === 1 ? "" : "s"} changed`
                      : "Clean working tree"}
                  </div>
                </button>
                {commits.map((c) => (
                  <button
                    key={c.sha}
                    type="button"
                    className={`commit-item ${selected?.kind === "commit" && selected.sha === c.sha ? "active" : ""}`}
                    onClick={() => setSelected({ kind: "commit", sha: c.sha })}
                  >
                    <div className="ci-subject">{c.subject}</div>
                    <div className="ci-meta">
                      <span className="ci-sha">{shortSha(c.sha)}</span>
                      <span className="truncate">{c.author}</span>
                      <span>·</span>
                      <span>{formatCommitDate(c.date)}</span>
                    </div>
                  </button>
                ))}
                {commits.length === 0 && (
                  <div className="small muted" style={{ padding: 14 }}>No commits yet.</div>
                )}
              </>
            )}
          </div>
        </div>
        )}

        <div className="git-col">
          <div className="git-col-head">
            <GitBranch size={15} style={{ color: "var(--accent)" }} />
            <span className="grow truncate">{selectedLabel}</span>
            {selected?.kind === "commit" && detail && (
              <span className="small muted">{detail.files.length} files</span>
            )}
            {selected?.kind === "working" && (
              <span className="small muted">{workingFiles.length} files</span>
            )}
          </div>
          <div className="git-col-body">
            {error && (
              <div className="banner error" style={{ margin: 12 }}>
                <AlertTriangle size={14} />
                <span className="grow">{error}</span>
              </div>
            )}
            {info?.merging && (
              <div className={`banner ${info.conflicts.length > 0 ? "error" : "info"} merge-banner`}>
                <AlertTriangle size={15} />
                <div className="grow">
                  <strong>Merge in progress.</strong>{" "}
                  {info.conflicts.length > 0
                    ? `${info.conflicts.length} conflicted file${info.conflicts.length === 1 ? "" : "s"}: ${info.conflicts.join(", ")}. Edit them, then stage each file.`
                    : "All conflicts resolved. Continue to finish the merge."}
                </div>
                <button
                  type="button"
                  className="btn sm primary"
                  disabled={info.conflicts.length > 0}
                  onClick={() => void continueMerge()}
                >
                  Continue
                </button>
                <button type="button" className="btn sm danger" onClick={() => void abortMerge()}>
                  Abort
                </button>
              </div>
            )}
            {selected?.kind === "commit" && detail && (
              <div style={{ padding: "12px 14px", borderBottom: "1px solid var(--border-soft)" }}>
                <div style={{ fontWeight: 700, fontSize: 14 }}>{detail.commit.subject}</div>
                {detail.body && (
                  <div className="small" style={{ whiteSpace: "pre-wrap", color: "var(--text-soft)", marginTop: 6 }}>
                    {detail.body}
                  </div>
                )}
                <div className="small muted" style={{ marginTop: 6 }}>
                  {detail.commit.author} &lt;{detail.commit.email}&gt; · {formatCommitDate(detail.commit.date)} ·{" "}
                  <span className="mono">{shortSha(detail.commit.sha)}</span>
                </div>
              </div>
            )}
            {loadingDetail && <div className="small muted" style={{ padding: 14 }}>Loading diff…</div>}
            {!loadingDetail && selected && selected.kind === "commit" && (
              <DiffView
                files={files}
                selectedFile={selectedFile}
                selectedHunk={selectedHunk}
                onSelectFile={(path) => {
                  setSelectedFile((cur) => (cur === path ? null : path));
                  setSelectedHunk(null);
                }}
                onSelectHunk={(path, hi) => {
                  setSelectedFile(path);
                  setSelectedHunk((cur) => (cur === hi && selectedFile === path ? null : hi));
                }}
              />
            )}
            {!loadingDetail && selected?.kind === "working" && (
              workingFiles.length === 0 ? (
                <DiffView files={[]} selectedFile={null} selectedHunk={null} onSelectFile={() => undefined} onSelectHunk={() => undefined} />
              ) : (
                <>
                  {stagedFiles.length > 0 && (
                    <div className="diff-group">
                      <div className="diff-group-head">
                        <span className="grow">
                          Staged changes <span className="badge green">{stagedFiles.length}</span>
                        </span>
                        <button type="button" className="btn ghost sm" onClick={() => void bulkAction("unstage")}>
                          Unstage all
                        </button>
                      </div>
                      <DiffView
                        files={stagedFiles}
                        selectedFile={selectedFile}
                        selectedHunk={selectedHunk}
                        onSelectFile={(path) => {
                          setSelectedFile((cur) => (cur === path ? null : path));
                          setSelectedHunk(null);
                        }}
                        onSelectHunk={(path, hi) => {
                          setSelectedFile(path);
                          setSelectedHunk((cur) => (cur === hi && selectedFile === path ? null : hi));
                        }}
                        {...workingFileActions}
                      />
                    </div>
                  )}
                  {unstagedFiles.length > 0 && (
                    <div className="diff-group">
                      <div className="diff-group-head">
                        <span className="grow">
                          Changes <span className="badge yellow">{unstagedFiles.length}</span>
                        </span>
                        <button type="button" className="btn ghost sm" onClick={() => void bulkAction("stage")}>
                          Stage all
                        </button>
                      </div>
                      <DiffView
                        files={unstagedFiles}
                        selectedFile={selectedFile}
                        selectedHunk={selectedHunk}
                        onSelectFile={(path) => {
                          setSelectedFile((cur) => (cur === path ? null : path));
                          setSelectedHunk(null);
                        }}
                        onSelectHunk={(path, hi) => {
                          setSelectedFile(path);
                          setSelectedHunk((cur) => (cur === hi && selectedFile === path ? null : hi));
                        }}
                        {...workingFileActions}
                      />
                    </div>
                  )}
                </>
              )
            )}
            {!selected && !loading && info?.is_repo && (
              <div className="empty-state">
                <p>Select a commit or the working changes to see the diff.</p>
              </div>
            )}
          </div>
        </div>

        {!rightOpen ? (
          <aside className="git-col git-rail">
            <button
              type="button"
              className="git-rail-btn"
              onClick={() => setRight(true)}
              title="Show AI review"
              aria-label="Show AI review"
            >
              <PanelRightOpen size={15} />
              <span>AI review</span>
            </button>
          </aside>
        ) : (
        <div className="git-col">
          <div className="git-col-head git-right-head">
            <button
              type="button"
              className={`tab ${rightTab === "ai" ? "active" : ""}`}
              onClick={() => setRightTab("ai")}
            >
              <Sparkles size={13} /> AI review
            </button>
            <button
              type="button"
              className={`tab ${rightTab === "github" ? "active" : ""}`}
              onClick={() => setRightTab("github")}
            >
              <GitPullRequest size={13} /> GitHub
              {ghStatus && ghStatus.state !== "none" && (
                <span className={`ci-dot ${ghStatus.state}`} title={`CI ${ghStatus.state}`} />
              )}
              {ghStatus && ghStatus.prs > 0 && <span className="badge">{ghStatus.prs}</span>}
            </button>
            <span className="grow" />
            {rightTab === "ai" && ai?.running && <Loader2 size={14} className="spin" style={{ color: "var(--accent-2)" }} />}
            <button
              type="button"
              className="btn ghost icon sm"
              onClick={() => setRight(false)}
              title="Collapse AI review"
              aria-label="Collapse AI review"
            >
              <PanelRightClose size={14} />
            </button>
          </div>
          {rightTab === "ai" ? (
            <div className="ai-panel">
            <div className="ai-panel-body" ref={aiBodyRef}>
              {!ai && (
                <div className="small muted" style={{ lineHeight: 1.6 }}>
                  Select a commit (or working changes) and optionally click a file or hunk header to narrow the
                  context. Then ask the model to review or explain the diff.
                </div>
              )}
              {ai?.error && (
                <div className="banner error" style={{ marginBottom: 10 }}>
                  <AlertTriangle size={14} />
                  <span className="grow">{ai.error}</span>
                </div>
              )}
              {ai && !ai.error && (
                <>
                  <div className="row wrap" style={{ marginBottom: 8 }}>
                    <span className="badge purple">
                      {ai.mode === "review" ? "Review" : ai.mode === "explain" ? "Explanation" : "Answer"}
                    </span>
                    {ai.running && <span className="small muted">thinking…</span>}
                  </div>
                  {ai.content ? (
                    <div className="msg-content" style={{ background: "transparent", border: "none", padding: 0 }}>
                      <Markdown>{ai.content}</Markdown>
                      {ai.running && <span className="typing-cursor" />}
                    </div>
                  ) : (
                    ai.running && <div className="small muted">Waiting for the model…</div>
                  )}
                </>
              )}
            </div>
            <div className="ai-panel-foot">
              <div className="ai-context-chip">
                Context: <strong>{selectedLabel}</strong>
                {selectedFile ? (
                  <>
                    {" · "}
                    <span className="mono">{selectedFile}</span>
                    {selectedHunk !== null ? ` · hunk ${selectedHunk + 1}` : ""}
                  </>
                ) : (
                  " · whole diff"
                )}
              </div>
              <ModelPicker
                providers={app.providers}
                providerId={selection.providerId}
                model={selection.model}
                onChange={setSelection}
                direction="up"
                align="right"
                disabled={!!ai?.running}
              />
              <div className="row">
                <button
                  type="button"
                  className="btn primary grow"
                  disabled={!selected || !!ai?.running}
                  onClick={() => void runAi("review")}
                >
                  <Search size={14} /> Review
                </button>
                <button
                  type="button"
                  className="btn grow"
                  disabled={!selected || !!ai?.running}
                  onClick={() => void runAi("explain")}
                >
                  <BookOpen size={14} /> Explain
                </button>
                {ai?.running && (
                  <button type="button" className="btn danger" onClick={() => void stopAi()} title="Stop">
                    <Square size={13} />
                  </button>
                )}
              </div>
              <div className="row">
                <input
                  className="input sm grow"
                  placeholder="Ask about this diff…"
                  value={question}
                  onChange={(e) => setQuestion(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && !ai?.running) void runAi("ask");
                  }}
                  disabled={!!ai?.running}
                />
                <button
                  type="button"
                  className="btn sm"
                  disabled={!selected || !question.trim() || !!ai?.running}
                  onClick={() => void runAi("ask")}
                  title="Ask"
                >
                  <Send size={13} />
                </button>
              </div>
            </div>
            </div>
          ) : (
            <GithubPanel projectId={app.activeProject.id} onOverview={handleGithubOverview} />
          )}
        </div>
        )}
      </div>
    </div>
  );
}
