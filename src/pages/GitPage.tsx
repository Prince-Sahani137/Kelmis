import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  BookOpen,
  GitBranch,
  History,
  Loader2,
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
} from "../lib/api";
import { useApp } from "../lib/ctx";
import { useModelSelection } from "../lib/useModelSelection";
import { formatCommitDate, shortSha } from "../lib/format";
import { GitActions } from "../components/GitActions";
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
  const [selection, setSelection] = useModelSelection(
    app.providers,
    app.defaultProvider,
    app.defaultModel,
    "kelmis.review.model",
  );

  const aiRef = useRef<AiState | null>(null);
  aiRef.current = ai;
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
          return;
        }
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

  return (
    <div className="page no-pad" style={{ padding: "16px 18px" }}>
      <div className="git-layout">
        <div className="git-col">
          <div className="git-col-head">
            <History size={15} style={{ color: "var(--accent-2)" }} />
            <span className="grow">History</span>
            {info?.is_repo && <span className="badge cyan">{info.branch || "detached"}</span>}
            <button type="button" className="btn ghost icon sm" onClick={() => void loadAll(true)} title="Refresh">
              <RefreshCw size={14} className={loading ? "spin" : ""} />
            </button>
          </div>
          {info?.is_repo && (
            <GitActions
              projectId={app.activeProject.id}
              branch={info.branch}
              changed={workingFiles.map((f) => f.new_path || f.old_path)}
              onDone={() => loadAll(false)}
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
            {!loadingDetail && selected && (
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
            {!selected && !loading && info?.is_repo && (
              <div className="empty-state">
                <p>Select a commit or the working changes to see the diff.</p>
              </div>
            )}
          </div>
        </div>

        <div className="git-col">
          <div className="ai-panel">
            <div className="git-col-head">
              <Sparkles size={15} style={{ color: "var(--accent-2)" }} />
              <span className="grow">AI review & explain</span>
              {ai?.running && <Loader2 size={14} className="spin" style={{ color: "var(--accent-2)" }} />}
            </div>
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
        </div>
      </div>
    </div>
  );
}
