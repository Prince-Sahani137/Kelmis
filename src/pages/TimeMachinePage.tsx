import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Camera,
  Clock,
  FileDiff,
  GitBranch,
  GitCommitHorizontal,
  History,
  Loader2,
  RefreshCw,
  RotateCcw,
  Trash2,
} from "lucide-react";
import {
  api,
  errorMessage,
  type Checkpoint,
  type CheckpointDiff,
  type CheckpointFile,
  type CommitDetail,
  type GitCommit,
  type GitInfo,
  type RestorePlan,
} from "../lib/api";
import { useApp } from "../lib/ctx";
import { formatBytes, formatCommitDate, relativeTime, shortSha } from "../lib/format";
import { DiffView } from "../components/DiffView";

export function TimeMachinePage() {
  const app = useApp();
  const projectId = app.activeProject?.id ?? "";
  const [checkpoints, setCheckpoints] = useState<Checkpoint[]>([]);
  const [description, setDescription] = useState("");
  const [tags, setTags] = useState("");
  const [creating, setCreating] = useState(false);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [files, setFiles] = useState<CheckpointFile[]>([]);
  const [diff, setDiff] = useState<CheckpointDiff | null>(null);
  const [diffTarget, setDiffTarget] = useState<string>("");
  const [plan, setPlan] = useState<RestorePlan | null>(null);
  const [restoring, setRestoring] = useState(false);
  const [busy, setBusy] = useState(false);
  const [tab, setTab] = useState<"snapshots" | "git">("snapshots");
  const [commits, setCommits] = useState<GitCommit[]>([]);
  const [gitInfo, setGitInfo] = useState<GitInfo | null>(null);
  const [selectedSha, setSelectedSha] = useState<string | null>(null);
  const [commitDetail, setCommitDetail] = useState<CommitDetail | null>(null);
  const [commitFile, setCommitFile] = useState<string | null>(null);
  const [commitHunk, setCommitHunk] = useState<number | null>(null);
  const [restoringCommit, setRestoringCommit] = useState<string | null>(null);

  const load = useCallback(async () => {
    if (!projectId) return;
    try {
      const [list, info, log] = await Promise.all([
        api.listCheckpoints(projectId),
        api.gitInfo(projectId).catch(() => null),
        api.gitLog(projectId, 100).catch(() => [] as GitCommit[]),
      ]);
      setCheckpoints(list);
      setGitInfo(info);
      setCommits(log);
      setSelectedId((cur) => (cur && list.some((c) => c.id === cur) ? cur : list[0]?.id ?? null));
      setSelectedSha((cur) => {
        if (cur && log.some((c) => c.sha === cur)) return cur;
        if (info?.head && log.some((c) => c.sha === info.head)) return info.head;
        return log[0]?.sha ?? null;
      });
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  }, [projectId, app]);

  useEffect(() => {
    void load();
  }, [load]);

  const selected = useMemo(() => checkpoints.find((c) => c.id === selectedId) ?? null, [checkpoints, selectedId]);

  useEffect(() => {
    setDiff(null);
    setPlan(null);
    setFiles([]);
    if (!selectedId) return;
    void api.checkpointFiles(selectedId).then(setFiles).catch(() => setFiles([]));
  }, [selectedId]);

  useEffect(() => {
    setCommitDetail(null);
    setCommitFile(null);
    setCommitHunk(null);
    if (!projectId || !selectedSha) return;
    let cancelled = false;
    void api
      .gitShow(projectId, selectedSha)
      .then((d) => {
        if (!cancelled) setCommitDetail(d);
      })
      .catch((e) => {
        if (!cancelled) app.toast(errorMessage(e), "error");
      });
    return () => {
      cancelled = true;
    };
  }, [projectId, selectedSha, app]);

  const create = async () => {
    if (!projectId) return;
    setCreating(true);
    try {
      const cp = await api.createCheckpoint(
        projectId,
        description.trim() || "Manual snapshot",
        tags.split(",").map((t) => t.trim()).filter(Boolean),
      );
      setDescription("");
      setTags("");
      setSelectedId(cp.id);
      app.toast(`Snapshot created (${cp.file_count} files)`, "success");
      await load();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setCreating(false);
    }
  };

  const showDiff = async (otherId: string) => {
    if (!projectId || !selectedId) return;
    setDiffTarget(otherId);
    try {
      setDiff(otherId === "workspace" ? await api.compareCheckpointWorkspace(projectId, selectedId) : await api.compareCheckpoints(selectedId, otherId));
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const previewRestore = async () => {
    if (!projectId || !selectedId) return;
    setBusy(true);
    try {
      const p = await api.planRestore(projectId, selectedId);
      setPlan(p);
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setBusy(false);
    }
  };

  const applyRestore = async () => {
    if (!projectId || !selectedId || !plan) return;
    const ok = await app.confirm({
      title: "Restore snapshot",
      message: `Restore ${selected?.description || selectedId} into ${app.activeProject?.path}?\n\nCurrent files will be backed up as a safety checkpoint first.`,
      confirmLabel: "Restore",
      danger: true,
    });
    if (!ok) return;
    setRestoring(true);
    try {
      const res = await api.restoreCheckpoint(projectId, selectedId, plan.plan_hash, true);
      app.toast(`Restored ${res.created + res.replaced} files, deleted ${res.deleted}. Backup snapshot ${res.backup_checkpoint_id.slice(0, 8)}`, "success");
      setPlan(null);
      setDiff(null);
      await load();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setRestoring(false);
    }
  };

  const remove = async (cp: Checkpoint) => {
    const ok = await app.confirm({
      title: "Delete snapshot",
      message: `Delete snapshot "${cp.description}"? This cannot be undone.`,
      confirmLabel: "Delete",
      danger: true,
    });
    if (!ok) return;
    try {
      await api.deleteCheckpoint(cp.id);
      app.toast("Snapshot deleted", "info");
      await load();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const restoreCommit = async (commit: GitCommit) => {
    if (!projectId || !app.activeProject) return;
    const ok = await app.confirm({
      title: "Move workspace to commit",
      message: `Move ${app.activeProject.name} to commit ${shortSha(commit.sha)} "${commit.subject}"?\n\nThis checks out that commit as detached HEAD. A safety snapshot is saved first, so you can come back through Time Machine. Uncommitted tracked changes that conflict with the checkout will block the move; untracked files are left in place.`,
      confirmLabel: "Restore to commit",
      danger: true,
    });
    if (!ok) return;
    setRestoringCommit(commit.sha);
    try {
      const message = await api.gitCheckoutCommit(projectId, commit.sha);
      app.toast(message, "success");
      await load();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setRestoringCommit(null);
    }
  };

  const selectedCommit = commits.find((c) => c.sha === selectedSha) ?? null;

  if (!projectId) {
    return (
      <div className="page">
        <div className="empty-state">
          <Clock size={30} />
          <h3>No workspace selected</h3>
          <p>Pick a project folder to snapshot, browse commits and restore its files.</p>
        </div>
      </div>
    );
  }

  return (
    <div className="page tm-page">
      <div className="page-header">
        <div>
          <h1>Time Machine</h1>
          <p>Browse local file snapshots and git commits, then restore the workspace to an earlier point. Restores keep a safety snapshot first.</p>
        </div>
        <button type="button" className="btn ghost" onClick={() => void load()}>
          <RefreshCw size={14} /> Refresh
        </button>
      </div>

      <div className="tabs" style={{ marginBottom: 14 }}>
        <button type="button" className={`tab ${tab === "snapshots" ? "active" : ""}`} onClick={() => setTab("snapshots")}>
          <Camera size={13} style={{ verticalAlign: -2, marginRight: 5 }} /> Snapshots ({checkpoints.length})
        </button>
        <button type="button" className={`tab ${tab === "git" ? "active" : ""}`} onClick={() => setTab("git")}>
          <History size={13} style={{ verticalAlign: -2, marginRight: 5 }} /> Git commits ({commits.length})
        </button>
      </div>

      {tab === "snapshots" && (
      <>
      <div className="card" style={{ marginBottom: 16 }}>
        <div className="row wrap">
          <input
            className="input"
            style={{ flex: 2, minWidth: 240 }}
            placeholder="Snapshot description (e.g. before refactor)"
            value={description}
            onChange={(e) => setDescription(e.target.value)}
          />
          <input
            className="input"
            style={{ flex: 1, minWidth: 160 }}
            placeholder="tags, comma separated"
            value={tags}
            onChange={(e) => setTags(e.target.value)}
          />
          <button type="button" className="btn primary" disabled={creating} onClick={() => void create()}>
            {creating ? <Loader2 size={14} className="spin" /> : <Camera size={14} />} Take snapshot
          </button>
        </div>
      </div>

      {checkpoints.length === 0 ? (
        <div className="tm-empty">
          <Camera size={30} style={{ color: "var(--accent)" }} />
          <h3>No snapshots yet</h3>
          <p>Take a snapshot above before letting an agent edit your files. Restores always save a safety snapshot first.</p>
        </div>
      ) : (
      <div className="tm-layout">
        <div className="stack">
          {checkpoints.map((cp) => (
            <button
              key={cp.id}
              type="button"
              className={`tm-item ${selectedId === cp.id ? "active" : ""}`}
              onClick={() => setSelectedId(cp.id)}
            >
              <div className="row" style={{ gap: 8 }}>
                <Camera size={14} />
                <strong className="grow truncate">{cp.description || "Snapshot"}</strong>
                <span className="small muted">{relativeTime(cp.created)}</span>
              </div>
              <div className="small muted">
                {cp.file_count} files · {formatBytes(cp.snapshot_bytes)} · {cp.reason}
                {cp.git_branch ? ` · ${cp.git_branch}` : ""}
                {cp.git_commit ? ` @ ${cp.git_commit.slice(0, 7)}` : ""}
              </div>
              {cp.tags.length > 0 && (
                <div className="row wrap" style={{ gap: 4, marginTop: 4 }}>
                  {cp.tags.map((t) => (
                    <span key={t} className="badge">{t}</span>
                  ))}
                </div>
              )}
            </button>
          ))}
        </div>

        <div className="stack">
          {selected ? (
            <>
              <div className="card">
                <div className="row wrap" style={{ justifyContent: "space-between" }}>
                  <div>
                    <div style={{ fontWeight: 700, fontSize: 15 }}>{selected.description || "Snapshot"}</div>
                    <div className="small muted mono">{selected.id} · {new Date(selected.created).toLocaleString()}</div>
                  </div>
                  <div className="row">
                    <button type="button" className="btn sm" disabled={busy} onClick={() => void previewRestore()}>
                      {busy ? <Loader2 size={12} className="spin" /> : <RotateCcw size={12} />} Restore…
                    </button>
                    <button type="button" className="btn ghost icon sm" title="Delete snapshot" onClick={() => void remove(selected)}>
                      <Trash2 size={13} />
                    </button>
                  </div>
                </div>
                <div className="row wrap" style={{ marginTop: 10 }}>
                  <select className="select sm" value={diffTarget} onChange={(e) => void showDiff(e.target.value)}>
                    <option value="">Compare with…</option>
                    <option value="workspace">Current workspace</option>
                    {checkpoints
                      .filter((c) => c.id !== selected.id)
                      .map((c) => (
                        <option key={c.id} value={c.id}>
                          {c.description || c.id} · {relativeTime(c.created)}
                        </option>
                      ))}
                  </select>
                  <span className="small muted">{files.length} files in snapshot</span>
                </div>
              </div>

              {plan && (
                <div className="card" style={{ borderColor: "var(--warn)" }}>
                  <div className="row" style={{ marginBottom: 8 }}>
                    <AlertTriangle size={15} style={{ color: "var(--warn)" }} />
                    <strong>Restore plan</strong>
                    <span className="small muted grow">Nothing has been changed yet.</span>
                    <button type="button" className="btn ghost sm" onClick={() => setPlan(null)}>Cancel</button>
                  </div>
                  <div className="small">
                    Creates {plan.creates.length} · replaces {plan.replaces.length} · deletes {plan.deletes.length}
                  </div>
                  {plan.warnings.length > 0 && (
                    <ul className="small" style={{ color: "var(--warn)", margin: "6px 0 0 18px" }}>
                      {plan.warnings.map((w) => (
                        <li key={w}>{w}</li>
                      ))}
                    </ul>
                  )}
                  <details style={{ marginTop: 8 }}>
                    <summary className="small muted" style={{ cursor: "pointer" }}>Show affected files</summary>
                    <div className="small mono" style={{ marginTop: 6, maxHeight: 200, overflow: "auto" }}>
                      {plan.creates.map((f) => <div key={`c-${f.relative}`} style={{ color: "var(--success)" }}>+ {f.relative}</div>)}
                      {plan.replaces.map((f) => <div key={`r-${f.relative}`} style={{ color: "var(--warn)" }}>~ {f.relative}</div>)}
                      {plan.deletes.map((f) => <div key={`d-${f}`} style={{ color: "var(--danger)" }}>- {f}</div>)}
                    </div>
                  </details>
                  <div className="row" style={{ marginTop: 10 }}>
                    <button type="button" className="btn primary" disabled={restoring} onClick={() => void applyRestore()}>
                      {restoring ? <Loader2 size={13} className="spin" /> : <RotateCcw size={13} />} Apply restore
                    </button>
                    <span className="small muted">A safety snapshot of the current files is created automatically.</span>
                  </div>
                </div>
              )}

              {diff && (
                <div className="card">
                  <div className="row" style={{ marginBottom: 6 }}>
                    <FileDiff size={14} />
                    <strong>Changes vs {diff.workspace ? "workspace" : diff.other_checkpoint_id?.slice(0, 8)}</strong>
                    <span className="small muted grow">{diff.unchanged} unchanged</span>
                  </div>
                  <div className="small mono" style={{ maxHeight: 260, overflow: "auto" }}>
                    {diff.added.map((d) => <div key={`a-${d.relative}`} style={{ color: "var(--success)" }}>+ {d.relative}</div>)}
                    {diff.modified.map((d) => <div key={`m-${d.relative}`} style={{ color: "var(--warn)" }}>~ {d.relative}</div>)}
                    {diff.removed.map((d) => <div key={`r-${d.relative}`} style={{ color: "var(--danger)" }}>- {d.relative}</div>)}
                    {diff.added.length + diff.modified.length + diff.removed.length === 0 && (
                      <div className="muted">No differences.</div>
                    )}
                  </div>
                </div>
              )}

              <div className="card">
                <div className="section-title" style={{ marginBottom: 6 }}>Files in this snapshot</div>
                <div className="small mono" style={{ maxHeight: 220, overflow: "auto" }}>
                  {files.map((f) => (
                    <div key={f.relative} className="truncate" title={f.relative}>
                      {f.relative} <span className="muted">· {formatBytes(f.size)}</span>
                    </div>
                  ))}
                </div>
              </div>
            </>
          ) : (
            <div className="card small muted">Select a snapshot to inspect, compare or restore it.</div>
          )}
        </div>
      </div>
      )}
      <div className="small muted" style={{ marginTop: 10 }}>
        Snapshots are stored locally in the Kelmis data folder. Restore runs are logged to the audit trail.
      </div>
      </>
      )}

      {tab === "git" && (
        <>
          <div className="tm-layout">
            <div className="stack">
              {gitInfo && !gitInfo.is_repo && (
                <div className="card small muted">This workspace is not a git repository. Run git init to see commits here.</div>
              )}
              {gitInfo?.is_repo && (
                <div className="card small">
                  <div className="row">
                    <GitBranch size={14} style={{ color: "var(--accent-2)" }} />
                    <strong>{gitInfo.branch === "HEAD" ? "detached HEAD" : gitInfo.branch}</strong>
                    <span className="small muted grow truncate mono">HEAD {shortSha(gitInfo.head)}</span>
                  </div>
                </div>
              )}
              {gitInfo?.is_repo && commits.length === 0 && (
                <div className="card small muted">No commits yet.</div>
              )}
              {commits.map((c) => (
                <button
                  key={c.sha}
                  type="button"
                  className={`tm-item ${selectedSha === c.sha ? "active" : ""}`}
                  onClick={() => setSelectedSha(c.sha)}
                >
                  <div className="row" style={{ gap: 8 }}>
                    <GitCommitHorizontal size={14} />
                    <strong className="grow truncate">{c.subject}</strong>
                    {c.sha === gitInfo?.head && <span className="badge green">HEAD</span>}
                  </div>
                  <div className="small muted">
                    <span className="mono">{shortSha(c.sha)}</span> · {c.author} · {formatCommitDate(c.date)}
                  </div>
                </button>
              ))}
            </div>

            <div className="stack">
              {selectedCommit ? (
                <>
                  <div className="card">
                    <div className="row wrap" style={{ justifyContent: "space-between", alignItems: "flex-start" }}>
                      <div className="min0">
                        <div style={{ fontWeight: 700, fontSize: 15 }}>{selectedCommit.subject}</div>
                        <div className="small muted mono">{selectedCommit.sha}</div>
                        <div className="small muted">
                          {selectedCommit.author} · {formatCommitDate(selectedCommit.date)}
                        </div>
                      </div>
                      <button
                        type="button"
                        className="btn sm primary"
                        disabled={restoringCommit === selectedCommit.sha}
                        onClick={() => void restoreCommit(selectedCommit)}
                      >
                        {restoringCommit === selectedCommit.sha ? <Loader2 size={12} className="spin" /> : <RotateCcw size={12} />}
                        Restore to this commit
                      </button>
                    </div>
                    {commitDetail?.body && (
                      <pre className="small" style={{ whiteSpace: "pre-wrap", marginTop: 10 }}>{commitDetail.body}</pre>
                    )}
                    <div className="small muted" style={{ marginTop: 8 }}>
                      Saves a safety snapshot, then checks out this commit as detached HEAD. Branch history stays intact.
                    </div>
                  </div>
                  {commitDetail && commitDetail.files.length > 0 && (
                    <div className="card" style={{ paddingLeft: 0, paddingRight: 0 }}>
                      <div className="row" style={{ padding: "0 12px 6px" }}>
                        <FileDiff size={14} />
                        <strong>Changes in this commit</strong>
                        <span className="small muted grow">{commitDetail.files.length} files</span>
                      </div>
                      <div className="tm-commit-diff">
                        <DiffView
                          files={commitDetail.files}
                          selectedFile={commitFile}
                          selectedHunk={commitHunk}
                          onSelectFile={(path) => {
                            setCommitFile(path);
                            setCommitHunk(null);
                          }}
                          onSelectHunk={(path, hunk) => {
                            setCommitFile(path);
                            setCommitHunk(hunk);
                          }}
                        />
                      </div>
                    </div>
                  )}
                </>
              ) : (
                <div className="card small muted">Select a commit to inspect it or move the workspace to it.</div>
              )}
            </div>
          </div>
        </>
      )}
    </div>
  );
}
