import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Loader2,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Square,
  Trash2,
  XCircle,
} from "lucide-react";
import {
  api,
  errorMessage,
  type CheckSpec,
  type VerificationProfile,
  type VerificationRun,
} from "../lib/api";
import { useApp } from "../lib/ctx";
import { relativeTime } from "../lib/format";

interface DraftCheck {
  key: string;
  name: string;
  program: string;
  args: string;
  cwd: string;
  timeout_ms: string;
}

function emptyCheck(): DraftCheck {
  return { key: Math.random().toString(36).slice(2), name: "", program: "", args: "", cwd: "", timeout_ms: "" };
}

function toSpec(c: DraftCheck, i: number, prefix: string): CheckSpec {
  return {
    id: `${prefix}-${i}-${Math.random().toString(36).slice(2, 7)}`,
    name: c.name.trim() || c.program.trim(),
    program: c.program.trim(),
    args: c.args.trim() ? c.args.trim().split(/\s+/) : [],
    cwd: c.cwd.trim() || null,
    timeout_ms: c.timeout_ms.trim() ? Number(c.timeout_ms) : null,
  };
}

function statusTone(status: string): string {
  if (status === "passed" || status === "completed") return "green";
  if (status === "failed" || status === "timed_out") return "red";
  if (status === "running" || status === "queued") return "cyan";
  if (status === "cancelled" || status === "skipped") return "yellow";
  return "";
}

function RunCard({ run, profileName, onChanged }: { run: VerificationRun; profileName: string; onChanged: () => void }) {
  const app = useApp();
  const [open, setOpen] = useState(run.status === "failed" || run.status === "running");
  const [expanded, setExpanded] = useState<string | null>(null);
  const passed = run.checks.filter((c) => c.status === "passed").length;
  const failed = run.checks.filter((c) => c.status === "failed" || c.status === "timed_out").length;
  const running = run.status === "running" || run.status === "queued";

  return (
    <div className="card" style={{ padding: 0, overflow: "hidden" }}>
      <div className="row" style={{ padding: "10px 14px", gap: 10 }}>
        <button type="button" className="btn ghost icon sm" onClick={() => setOpen((v) => !v)} aria-label="Toggle run details">
          {open ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
        </button>
        <span className={`badge ${statusTone(run.status)}`}>
          {running && <Loader2 size={10} className="spin" />}
          {run.status.replace("_", " ")}
        </span>
        <div className="grow min0">
          <div className="truncate" style={{ fontWeight: 600 }}>{profileName || run.profile_id || "Single check"}</div>
          <div className="small muted">
            {passed} passed · {failed} failed · {run.checks.length} checks · {relativeTime(run.created)}
          </div>
        </div>
        {failed > 0 && !running && (
          <button
            type="button"
            className="btn sm"
            onClick={() =>
              void api
                .verifyRerun(run.id, true)
                .then(() => app.toast("Re-running failed checks", "info"))
                .then(onChanged)
                .catch((e) => app.toast(errorMessage(e), "error"))
            }
          >
            <RotateCcw size={12} /> Rerun failed
          </button>
        )}
        {running && (
          <button
            type="button"
            className="btn sm danger"
            onClick={() => void api.verifyCancel(run.id).then(onChanged).catch((e) => app.toast(errorMessage(e), "error"))}
          >
            <Square size={12} /> Cancel
          </button>
        )}
      </div>
      {open && (
        <div style={{ borderTop: "1px solid var(--border-soft)", padding: "8px 14px 12px" }}>
          {run.checks.length === 0 && <div className="small muted">No checks recorded yet.</div>}
          {run.checks.map((c) => {
            const show = expanded === c.id;
            return (
              <div key={c.id} className="tool-row">
                <div className="tool-row-head" onClick={() => setExpanded(show ? null : c.id)}>
                  {show ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
                  {c.status === "passed" ? (
                    <CheckCircle2 size={13} style={{ color: "var(--success)" }} />
                  ) : c.status === "failed" || c.status === "timed_out" ? (
                    <XCircle size={13} style={{ color: "var(--danger)" }} />
                  ) : (
                    <ShieldCheck size={13} style={{ color: "var(--accent-2)" }} />
                  )}
                  <strong style={{ fontSize: 12.5 }}>{c.name}</strong>
                  <span className="badge">{c.status}</span>
                  <span className="grow small muted truncate mono">{c.program} {c.args.join(" ")}</span>
                  <span className="small muted">{c.duration_ms} ms</span>
                </div>
                {show && (
                  <div className="tool-row-body">
                    <div className="small muted">
                      exit code: {c.exit_code ?? "—"} · cwd: <span className="mono">{c.cwd || "workspace"}</span>
                      {c.timed_out && " · timed out"}
                      {c.cancelled && " · cancelled"}
                    </div>
                    {c.error_output && (
                      <>
                        <div className="small muted">stderr</div>
                        <pre className="tool-result" style={{ color: "#fca5a5" }}>{c.error_output}</pre>
                      </>
                    )}
                    {c.output && (
                      <>
                        <div className="small muted">stdout</div>
                        <pre className="tool-result">{c.output}</pre>
                      </>
                    )}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

export function VerifyPage() {
  const app = useApp();
  const projectId = app.activeProject?.id ?? "";
  const [profiles, setProfiles] = useState<VerificationProfile[]>([]);
  const [runs, setRuns] = useState<VerificationRun[]>([]);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [checks, setChecks] = useState<DraftCheck[]>([{ ...emptyCheck(), name: "Tests", program: "cargo", args: "test" }]);
  const [saving, setSaving] = useState(false);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [showForm, setShowForm] = useState(false);

  const load = useCallback(async () => {
    if (!projectId) return;
    try {
      const [p, r] = await Promise.all([api.verifyProfiles(projectId), api.verifyRuns(projectId)]);
      setProfiles(p);
      setRuns(r);
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  }, [projectId, app]);

  useEffect(() => {
    void load();
  }, [load]);

  // Refresh live runs until they settle.
  const anyRunning = useMemo(() => runs.some((r) => r.status === "running" || r.status === "queued"), [runs]);
  useEffect(() => {
    if (!anyRunning) return;
    const timer = window.setInterval(() => void load(), 1500);
    return () => window.clearInterval(timer);
  }, [anyRunning, load]);

  const profileNames = useMemo(() => new Map(profiles.map((p) => [p.id, p.name])), [profiles]);

  const startEdit = (p: VerificationProfile) => {
    setEditingId(p.id);
    setName(p.name);
    setDescription(p.description);
    setChecks(
      p.checks.length
        ? p.checks.map((c) => ({
            key: c.id,
            name: c.name,
            program: c.program,
            args: c.args.join(" "),
            cwd: c.cwd ?? "",
            timeout_ms: c.timeout_ms ? String(c.timeout_ms) : "",
          }))
        : [emptyCheck()],
    );
    setShowForm(true);
  };

  const resetForm = () => {
    setEditingId(null);
    setName("");
    setDescription("");
    setChecks([emptyCheck()]);
    setShowForm(false);
  };

  const save = async () => {
    if (!projectId || !name.trim()) return;
    if (checks.some((c) => !c.program.trim())) {
      app.toast("Every check needs a program to run.", "error");
      return;
    }
    setSaving(true);
    try {
      const prefix = editingId ?? "check";
      await api.verifySaveProfile({
        id: editingId,
        project_id: projectId,
        name: name.trim(),
        description: description.trim(),
        checks: checks.map((c, i) => toSpec(c, i, prefix)),
      });
      app.toast(editingId ? "Profile updated" : "Profile saved", "success");
      resetForm();
      await load();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setSaving(false);
    }
  };

  const runProfile = async (p: VerificationProfile) => {
    const ok = await app.confirm({
      title: "Run verification",
      message: `Run "${p.name}" in ${app.activeProject?.path}?\n\nThis executes: ${p.checks.map((c) => `${c.program} ${c.args.join(" ")}`).join(", ")}`,
      confirmLabel: "Run checks",
      danger: true,
    });
    if (!ok) return;
    setBusyId(p.id);
    try {
      const run = await api.verifyRun(projectId, p.id, true);
      setRuns((prev) => [run, ...prev]);
      app.toast(`Started ${p.name}`, "info");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setBusyId(null);
    }
  };

  if (!projectId) {
    return (
      <div className="page">
        <div className="empty-state">
          <ShieldCheck size={30} />
          <h3>No workspace selected</h3>
          <p>Pick a project folder first. Verification checks run inside the workspace.</p>
        </div>
      </div>
    );
  }

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1>Verification</h1>
          <p>Run repeatable build, test and lint checks against the workspace. Every command is shown before it runs.</p>
        </div>
        <div className="row">
          <button type="button" className="btn ghost" onClick={() => void load()}>
            <RefreshCw size={14} /> Refresh
          </button>
          <button type="button" className="btn primary" onClick={() => (showForm ? resetForm() : setShowForm(true))}>
            <Plus size={14} /> New profile
          </button>
        </div>
      </div>

      {showForm && (
        <div className="card stack" style={{ marginBottom: 16 }}>
          <div style={{ fontWeight: 700 }}>{editingId ? "Edit verification profile" : "New verification profile"}</div>
          <div className="row wrap">
            <input className="input" style={{ flex: 1, minWidth: 200 }} placeholder="Profile name (e.g. Rust checks)" value={name} onChange={(e) => setName(e.target.value)} />
            <input className="input" style={{ flex: 2, minWidth: 240 }} placeholder="Description (optional)" value={description} onChange={(e) => setDescription(e.target.value)} />
          </div>
          {checks.map((c, idx) => (
            <div key={c.key} className="row wrap" style={{ alignItems: "flex-end" }}>
              <div className="field" style={{ flex: 1, minWidth: 130, margin: 0 }}>
                <label>Name</label>
                <input className="input sm" value={c.name} placeholder="Tests" onChange={(e) => setChecks((prev) => prev.map((x, i) => (i === idx ? { ...x, name: e.target.value } : x)))} />
              </div>
              <div className="field" style={{ flex: 1, minWidth: 110, margin: 0 }}>
                <label>Program</label>
                <input className="input sm mono" value={c.program} placeholder="cargo" onChange={(e) => setChecks((prev) => prev.map((x, i) => (i === idx ? { ...x, program: e.target.value } : x)))} />
              </div>
              <div className="field" style={{ flex: 2, minWidth: 160, margin: 0 }}>
                <label>Arguments</label>
                <input className="input sm mono" value={c.args} placeholder="test --all" onChange={(e) => setChecks((prev) => prev.map((x, i) => (i === idx ? { ...x, args: e.target.value } : x)))} />
              </div>
              <div className="field" style={{ width: 120, margin: 0 }}>
                <label>Subfolder</label>
                <input className="input sm mono" value={c.cwd} placeholder="optional" onChange={(e) => setChecks((prev) => prev.map((x, i) => (i === idx ? { ...x, cwd: e.target.value } : x)))} />
              </div>
              <div className="field" style={{ width: 100, margin: 0 }}>
                <label>Timeout ms</label>
                <input className="input sm mono" value={c.timeout_ms} placeholder="300000" onChange={(e) => setChecks((prev) => prev.map((x, i) => (i === idx ? { ...x, timeout_ms: e.target.value } : x)))} />
              </div>
              <button type="button" className="btn ghost icon sm" title="Remove check" disabled={checks.length === 1} onClick={() => setChecks((prev) => prev.filter((_, i) => i !== idx))}>
                <Trash2 size={13} />
              </button>
            </div>
          ))}
          <div className="row">
            <button type="button" className="btn sm" onClick={() => setChecks((prev) => [...prev, emptyCheck()])}>
              <Plus size={12} /> Add check
            </button>
            <span className="grow" />
            <button type="button" className="btn" onClick={resetForm}>Cancel</button>
            <button type="button" className="btn primary" disabled={saving || !name.trim()} onClick={() => void save()}>
              {saving ? <Loader2 size={13} className="spin" /> : null} Save profile
            </button>
          </div>
        </div>
      )}

      <div className="section-title" style={{ marginBottom: 8 }}>Profiles</div>
      {profiles.length === 0 && (
        <div className="card" style={{ color: "var(--muted)", marginBottom: 18 }}>
          No verification profiles yet. Create one above — e.g. <span className="mono">cargo test</span> or <span className="mono">npm test</span>.
        </div>
      )}
      <div className="stack" style={{ marginBottom: 22 }}>
        {profiles.map((p) => (
          <div key={p.id} className="card">
            <div className="row wrap">
              <div className="grow min0">
                <div style={{ fontWeight: 700 }}>{p.name}</div>
                {p.description && <div className="small muted">{p.description}</div>}
                <div className="small muted mono" style={{ marginTop: 4 }}>
                  {p.checks.map((c) => `${c.program} ${c.args.join(" ")}`.trim()).join("  ·  ")}
                </div>
              </div>
              <button type="button" className="btn sm primary" disabled={busyId === p.id} onClick={() => void runProfile(p)}>
                {busyId === p.id ? <Loader2 size={12} className="spin" /> : <Play size={12} />} Run
              </button>
              <button type="button" className="btn sm" onClick={() => startEdit(p)}>Edit</button>
              <button
                type="button"
                className="btn ghost icon sm"
                title="Delete profile"
                onClick={async () => {
                  const ok = await app.confirm({
                    title: "Delete profile",
                    message: `Delete profile "${p.name}"? Past runs are kept.`,
                    confirmLabel: "Delete",
                    danger: true,
                  });
                  if (!ok) return;
                  try {
                    await api.verifyDeleteProfile(p.id);
                    await load();
                  } catch (e) {
                    app.toast(errorMessage(e), "error");
                  }
                }}
              >
                <Trash2 size={13} />
              </button>
            </div>
          </div>
        ))}
      </div>

      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div className="section-title">Runs</div>
        <span className="small muted">{anyRunning ? "A run is in progress…" : "Showing the latest runs for this workspace"}</span>
      </div>
      {runs.length === 0 && <div className="card small muted">No verification runs yet.</div>}
      <div className="stack">
        {runs.map((r) => (
          <RunCard key={r.id} run={r} profileName={profileNames.get(r.profile_id) ?? ""} onChanged={load} />
        ))}
      </div>
      {runs.some((r) => r.status === "failed") && (
        <div className="banner error small" style={{ marginTop: 12 }}>
          <AlertTriangle size={13} /> Some checks failed — open a run above to inspect output.
        </div>
      )}
    </div>
  );
}
