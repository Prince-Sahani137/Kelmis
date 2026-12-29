import { useCallback, useEffect, useMemo, useState } from "react";
import {
  ChevronDown,
  ChevronRight,
  Clock,
  ListChecks,
  Loader2,
  Plus,
  RefreshCw,
  Trash2,
} from "lucide-react";
import { api, errorMessage, type SchedulerDecision, type Task } from "../lib/api";
import { useApp } from "../lib/ctx";
import { relativeTime } from "../lib/format";

function statusTone(status: string): string {
  if (status === "completed") return "green";
  if (status === "failed") return "red";
  if (status === "running" || status === "queued") return "cyan";
  if (status === "waiting_approval" || status === "paused") return "yellow";
  return "";
}

const ACTIONS: Record<string, string[]> = {
  draft: ["queue"],
  queued: ["pause", "cancel"],
  waiting_approval: ["cancel"],
  running: ["pause", "cancel"],
  paused: ["resume", "cancel"],
  failed: ["retry"],
  cancelled: ["queue"],
};

export function TasksPage() {
  const app = useApp();
  const projectId = app.activeProject?.id ?? "";
  const [tasks, setTasks] = useState<Task[]>([]);
  const [title, setTitle] = useState("");
  const [description, setDescription] = useState("");
  const [agent, setAgent] = useState("opencode");
  const [priority, setPriority] = useState(3);
  const [maxRetries, setMaxRetries] = useState(2);
  const [permissionProfile, setPermissionProfile] = useState("standard");
  const [deps, setDeps] = useState<string[]>([]);
  const [expanded, setExpanded] = useState<string | null>(null);
  const [history, setHistory] = useState<Record<string, SchedulerDecision[]>>({});
  const [decisions, setDecisions] = useState<SchedulerDecision[]>([]);
  const [creating, setCreating] = useState(false);

  const load = useCallback(async () => {
    if (!projectId) return;
    try {
      const [list, recent] = await Promise.all([api.listTasks(projectId), api.schedulerDecisions(60)]);
      setTasks(list);
      setDecisions(recent);
      setDeps((prev) => prev.filter((id) => list.some((t) => t.id === id)));
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  }, [projectId, app]);

  useEffect(() => {
    if (!projectId) return;
    // the tick starts approved tasks and closes finished ones
    const tick = () => void api.schedulerTick().then(load).catch(() => {});
    void load();
    void tick();
    const timer = window.setInterval(tick, 3000);
    return () => window.clearInterval(timer);
  }, [projectId, load]);

  const byId = useMemo(() => new Map(tasks.map((t) => [t.id, t])), [tasks]);

  if (!projectId) {
    return (
      <div className="page">
        <div className="empty-state">
          <ListChecks size={30} />
          <h3>No workspace selected</h3>
          <p>Pick a workspace project first. Tasks run agents inside that workspace.</p>
        </div>
      </div>
    );
  }

  const add = async () => {
    if (!title.trim()) return;
    setCreating(true);
    try {
      const task = await api.createTask({
        project_id: projectId,
        title: title.trim(),
        description: description.trim(),
        assigned_agent: agent,
        priority,
        max_retries: maxRetries,
        dependencies: deps,
        permission_profile: permissionProfile,
        requires_approval: true,
      });
      await api.taskAction(task.id, "queue");
      setTitle("");
      setDescription("");
      setDeps([]);
      await load();
      app.toast("Task queued — approve it when the agent asks", "success");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setCreating(false);
    }
  };

  const act = async (id: string, action: string) => {
    if (action === "cancel") {
      const ok = await app.confirm({ title: "Cancel task", message: "Cancel this task?", confirmLabel: "Cancel task", danger: true });
      if (!ok) return;
    }
    if (action === "retry" || action === "resume") {
      const label = action === "retry" ? "Retry" : "Resume";
      const ok = await app.confirm({
        title: `${label} task`,
        message: `${label} this task? It will start an agent session that needs your approval.`,
        confirmLabel: label,
      });
      if (!ok) return;
    }
    try {
      await api.taskAction(id, action);
      await load();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const remove = async (t: Task) => {
    if (t.status === "running") return;
    const ok = await app.confirm({ title: "Delete task", message: `Delete task "${t.title}"?`, confirmLabel: "Delete", danger: true });
    if (!ok) return;
    try {
      await api.deleteTask(t.id);
      await load();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const toggleHistory = async (id: string) => {
    if (expanded === id) {
      setExpanded(null);
      return;
    }
    setExpanded(id);
    try {
      const rows = await api.taskHistory(id);
      setHistory((prev) => ({ ...prev, [id]: rows }));
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const candidates = tasks.filter((t) => !["cancelled", "failed"].includes(t.status));

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1>Tasks</h1>
          <p>Queue work for agents with dependencies, priorities and retries. Every run asks for approval before it starts.</p>
        </div>
        <button type="button" className="btn ghost" onClick={() => void load()}>
          <RefreshCw size={14} /> Refresh
        </button>
      </div>

      <div className="card stack" style={{ marginBottom: 16 }}>
        <div className="row wrap">
          <input
            className="input"
            style={{ flex: 2, minWidth: 220 }}
            aria-label="Task title"
            placeholder="What should get done?"
            value={title}
            onChange={(e) => setTitle(e.target.value)}
          />
          <select className="select" aria-label="Agent" value={agent} onChange={(e) => setAgent(e.target.value)}>
            <option value="opencode">OpenCode</option>
            <option value="claude">Claude Code</option>
            <option value="codex">Codex</option>
          </select>
          <select className="select" aria-label="Priority" value={priority} onChange={(e) => setPriority(Number(e.target.value))} title="Priority (higher runs first)">
            {[5, 4, 3, 2, 1].map((n) => (
              <option key={n} value={n}>Priority {n}</option>
            ))}
          </select>
          <select className="select" aria-label="Permission profile" value={permissionProfile} onChange={(e) => setPermissionProfile(e.target.value)} title="Permission profile">
            <option value="standard">standard permissions</option>
            <option value="read_only">read-only (where supported)</option>
          </select>
          <select className="select" aria-label="Max retries" value={maxRetries} onChange={(e) => setMaxRetries(Number(e.target.value))} title="Max retries">
            {[0, 1, 2, 3, 5].map((n) => (
              <option key={n} value={n}>Retries {n}</option>
            ))}
          </select>
        </div>
        <textarea
          className="textarea"
          rows={2}
          aria-label="Task details"
          placeholder="Details for the agent (optional)"
          value={description}
          onChange={(e) => setDescription(e.target.value)}
        />
        {candidates.length > 0 && (
          <details>
            <summary className="small muted" style={{ cursor: "pointer" }}>
              Depends on… {deps.length > 0 ? `(${deps.length} selected)` : "(optional)"}
            </summary>
            <div className="row wrap" style={{ gap: 6, marginTop: 8 }}>
              {candidates.map((t) => (
                <label key={t.id} className="check-chip">
                  <input
                    type="checkbox"
                    checked={deps.includes(t.id)}
                    onChange={(e) => setDeps((prev) => (e.target.checked ? [...prev, t.id] : prev.filter((x) => x !== t.id)))}
                  />
                  <span className="truncate" style={{ maxWidth: 220 }}>{t.title}</span>
                  <span className="small muted">· {t.status}</span>
                </label>
              ))}
            </div>
          </details>
        )}
        <div className="row">
          <button type="button" className="btn primary" disabled={creating || !title.trim()} onClick={() => void add()}>
            {creating ? <Loader2 size={13} className="spin" /> : <Plus size={13} />} Add task
          </button>
          <span className="small muted">Dependent tasks wait until their prerequisites complete.</span>
        </div>
      </div>

      {tasks.length === 0 && (
        <div className="card small muted">No tasks yet. Add one above — you’ll be asked to approve it before it runs.</div>
      )}
      <div className="stack">
        {tasks.map((t) => {
          const actions = ACTIONS[t.status] ?? [];
          const open = expanded === t.id;
          const hist = history[t.id];
          return (
            <div key={t.id} className="card">
              <div className="row wrap">
                <span className={`badge ${statusTone(t.status)}`}>
                  {t.status === "running" && <Loader2 size={10} className="spin" />}
                  {t.status.replace("_", " ")}
                </span>
                <div className="grow min0">
                  <div style={{ fontWeight: 650 }}>{t.title}</div>
                  <div className="small muted">
                    {t.assigned_agent} · priority {t.priority} · {relativeTime(t.updated || t.created)}
                    {t.last_decision ? ` · ${t.last_decision}` : ""}
                    {t.verification_status ? ` · verify: ${t.verification_status}` : ""}
                    {t.retry_count > 0 ? ` · retries ${t.retry_count}/${t.max_retries}` : ""}
                  </div>
                </div>
                {actions.map((a) => (
                  <button key={a} type="button" className={`btn sm ${a === "cancel" ? "danger" : a === "queue" ? "primary" : ""}`} onClick={() => void act(t.id, a)}>
                    {a}
                  </button>
                ))}
                <button type="button" className="btn ghost icon sm" title="Scheduler history" onClick={() => void toggleHistory(t.id)}>
                  {open ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
                </button>
                {t.status !== "running" && (
                  <button type="button" className="btn ghost icon sm" title="Delete task" onClick={() => void remove(t)}>
                    <Trash2 size={13} />
                  </button>
                )}
              </div>
              {t.description && <div className="small muted" style={{ marginTop: 6, whiteSpace: "pre-wrap" }}>{t.description}</div>}
              {t.error && <div className="small" style={{ color: "var(--danger)", marginTop: 6 }}>{t.error}</div>}
              {t.dependencies.length > 0 && (
                <div className="row wrap" style={{ gap: 4, marginTop: 8 }}>
                  <span className="small muted">Waits for:</span>
                  {t.dependencies.map((d) => (
                    <span key={d} className={`badge ${byId.get(d)?.status === "completed" ? "green" : ""}`}>
                      {byId.get(d)?.title ?? d.slice(0, 8)} · {byId.get(d)?.status ?? "missing"}
                    </span>
                  ))}
                </div>
              )}
              {open && (
                <div style={{ marginTop: 10, borderTop: "1px solid var(--border-soft)", paddingTop: 8 }}>
                  <div className="small muted" style={{ marginBottom: 4 }}><Clock size={11} style={{ verticalAlign: -1 }} /> Scheduler decisions</div>
                  {(!hist || hist.length === 0) && <div className="small muted">No decisions recorded for this task yet.</div>}
                  {(hist ?? []).map((d) => (
                    <div key={d.id} className="small">
                      <span className="muted">{relativeTime(d.ts)}</span> · <strong>{d.decision}</strong> — {d.reason}
                    </div>
                  ))}
                  <div className="row wrap" style={{ gap: 6, marginTop: 8 }}>
                    <button type="button" className="btn sm" onClick={() => void api.taskAssign(t.id, t.assigned_agent === "opencode" ? "claude" : t.assigned_agent === "claude" ? "codex" : "opencode").then(load).catch((e) => app.toast(errorMessage(e), "error"))}>
                      Reassign agent
                    </button>
                  </div>
                </div>
              )}
            </div>
          );
        })}
      </div>

      {decisions.length > 0 && (
        <details style={{ marginTop: 20 }}>
          <summary className="section-title" style={{ cursor: "pointer" }}>Recent scheduler decisions ({decisions.length})</summary>
          <div className="card small" style={{ marginTop: 8, maxHeight: 260, overflow: "auto" }}>
            {decisions.map((d) => (
              <div key={d.id} style={{ padding: "3px 0" }}>
                <span className="muted">{relativeTime(d.ts)}</span> · <span className="mono">{d.task_id.slice(0, 8)}</span> · <strong>{d.decision}</strong> — {d.reason}
              </div>
            ))}
          </div>
        </details>
      )}
    </div>
  );
}
