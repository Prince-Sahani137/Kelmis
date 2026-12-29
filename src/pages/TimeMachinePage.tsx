import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Camera,
  Clock,
  FileDiff,
  Loader2,
  Plus,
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
  type RestorePlan,
} from "../lib/api";
import { useApp } from "../lib/ctx";
import { formatBytes, relativeTime } from "../lib/format";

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

  const load = useCallback(async () => {
    if (!projectId) return;
    try {
      const list = await api.listCheckpoints(projectId);
      setCheckpoints(list);
      setSelectedId((cur) => (cur && list.some((c) => c.id === cur) ? cur : list[0]?.id ?? null));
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

  if (!projectId) {
    return (
      <div className="page">
        <div className="empty-state">
          <Clock size={30} />
          <h3>No workspace selected</h3>
          <p>Pick a project folder to snapshot and restore its files.</p>
        </div>
      </div>
    );
  }

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1>Time Machine</h1>
          <p>Local file snapshots of the workspace. Restores always show a plan first and keep a backup snapshot.</p>
        </div>
        <button type="button" className="btn ghost" onClick={() => void load()}>
          <RefreshCw size={14} /> Refresh
        </button>
      </div>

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

      <div className="tm-layout">
        <div className="stack">
          {checkpoints.length === 0 && (
            <div className="card small muted">No snapshots yet. Take one above before letting an agent edit your files.</div>
          )}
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
      <div className="small muted" style={{ marginTop: 10 }}>
        Snapshots are stored locally in the Kelmis data folder. Restore runs are logged to the audit trail.
      </div>
    </div>
  );
}
