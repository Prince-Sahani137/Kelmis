import { useCallback, useEffect, useMemo, useState } from "react";
import {
  BookOpen,
  CheckCircle2,
  Loader2,
  Play,
  Plus,
  RefreshCw,
  Sparkles,
  Trash2,
  Workflow,
} from "lucide-react";
import { api, errorMessage, type Skill, type SkillExecution } from "../lib/api";
import { useApp } from "../lib/ctx";
import { relativeTime } from "../lib/format";

function kindTone(kind: string): string {
  return kind === "recipe" ? "purple" : "cyan";
}

export function SkillsPage() {
  const app = useApp();
  const projectId = app.activeProject?.id ?? "";
  const [tab, setTab] = useState<"installed" | "catalog">("installed");
  const [installed, setInstalled] = useState<Skill[]>([]);
  const [catalog, setCatalog] = useState<Skill[]>([]);
  const [executions, setExecutions] = useState<SkillExecution[]>([]);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [selectedId, setSelectedId] = useState("");
  const [runtime, setRuntime] = useState("opencode");
  const [model, setModel] = useState("");
  const [input, setInput] = useState("");
  const [running, setRunning] = useState(false);
  const [showForm, setShowForm] = useState(false);
  const [form, setForm] = useState({ name: "", kind: "skill", description: "", prompt: "" });

  const load = useCallback(async () => {
    try {
      const [mine, cat, runs] = await Promise.all([
        api.listSkills(projectId || null),
        api.skillsCatalog(),
        api.skillExecutions(null),
      ]);
      setInstalled(mine);
      setCatalog(cat);
      setExecutions(runs);
      setSelectedId((cur) => (cur && mine.some((s) => s.id === cur) ? cur : mine.find((s) => s.enabled)?.id ?? ""));
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  }, [projectId, app]);

  useEffect(() => {
    void load();
  }, [load]);

  // Refresh executions while a skill or recipe is still running.
  const anyRunning = useMemo(() => executions.some((e) => e.status === "running"), [executions]);
  useEffect(() => {
    if (!anyRunning) return;
    const timer = window.setInterval(() => void load(), 3000);
    return () => window.clearInterval(timer);
  }, [anyRunning, load]);

  const selected = useMemo(() => installed.find((s) => s.id === selectedId) ?? null, [installed, selectedId]);
  const names = useMemo(() => new Map([...installed, ...catalog].map((s) => [s.id, s.name])), [installed, catalog]);

  const install = async (id: string) => {
    setBusyId(id);
    try {
      const s = await api.installSkill(id);
      app.toast(`${s.name} installed`, "success");
      setTab("installed");
      setSelectedId(s.id);
      await load();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setBusyId(null);
    }
  };

  const toggle = async (s: Skill) => {
    try {
      await api.setSkillEnabled(s.id, !s.enabled);
      await load();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const remove = async (s: Skill) => {
    const ok = await app.confirm({ title: "Remove skill", message: `Remove "${s.name}"?`, confirmLabel: "Remove", danger: true });
    if (!ok) return;
    try {
      await api.deleteSkill(s.id);
      app.toast("Removed", "info");
      await load();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const createCustom = async () => {
    if (!form.name.trim() || !form.prompt.trim()) {
      app.toast("A skill needs a name and instructions.", "error");
      return;
    }
    let manifest: Record<string, unknown>;
    if (form.kind === "recipe") {
      const steps = form.prompt
        .split("\n")
        .map((line) => line.trim())
        .filter(Boolean)
        .map((line, i) => {
          const [title, ...rest] = line.split(":");
          return rest.length > 0
            ? { title: title.trim() || `Step ${i + 1}`, prompt: rest.join(":").trim() }
            : { title: `Step ${i + 1}`, prompt: line };
        });
      manifest = { steps };
    } else {
      manifest = { prompt: form.prompt.trim() };
    }
    try {
      const s = await api.saveSkill({
        kind: form.kind,
        name: form.name.trim(),
        description: form.description.trim(),
        manifest,
        project_id: projectId,
        runtime_compat: ["opencode", "claude", "codex"],
      });
      setForm({ name: "", kind: "skill", description: "", prompt: "" });
      setShowForm(false);
      setSelectedId(s.id);
      app.toast(`${s.name} saved`, "success");
      await load();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const execute = async () => {
    if (!selected || !app.activeProject) return;
    const what =
      selected.kind === "recipe"
        ? `This recipe will queue a task graph in Tasks (${String((selected.manifest as { steps?: unknown[] }).steps?.length ?? 0)} steps).`
        : `This starts a ${runtime} agent session in ${app.activeProject.path}.`;
    const ok = await app.confirm({
      title: "Run skill",
      message: `Run "${selected.name}"?\n\n${what}`,
      confirmLabel: "Run",
      danger: true,
    });
    if (!ok) return;
    setRunning(true);
    try {
      const exec = await api.executeSkill({
        skill_id: selected.id,
        project_id: app.activeProject.id,
        workspace: app.activeProject.path,
        runtime,
        model: model.trim() || null,
        input: input.trim() || null,
        confirmed: true,
      });
      setInput("");
      app.toast(
        selected.kind === "recipe" ? `Recipe queued: ${String(exec.result.steps ?? "")} steps in Tasks` : "Session started",
        "success",
      );
      await load();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setRunning(false);
    }
  };

  const stepsPreview = selected?.kind === "recipe"
    ? ((selected.manifest as { steps?: Array<{ title: string; prompt: string }> }).steps ?? [])
    : [];

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1>Skills &amp; Recipes</h1>
          <p>Reusable prompts (skills) and multi-step workflows (recipes). A skill starts an agent session; a recipe expands into a task graph you approve.</p>
        </div>
        <div className="row">
          <button type="button" className="btn ghost" onClick={() => void load()}>
            <RefreshCw size={14} /> Refresh
          </button>
          <button type="button" className="btn primary" onClick={() => setShowForm((v) => !v)}>
            <Plus size={14} /> New skill
          </button>
        </div>
      </div>

      {showForm && (
        <div className="card stack" style={{ marginBottom: 16 }}>
          <div style={{ fontWeight: 700 }}>New custom skill</div>
          <div className="row wrap">
            <input className="input" style={{ flex: 2, minWidth: 200 }} placeholder="Name" value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} />
            <select className="select" value={form.kind} onChange={(e) => setForm({ ...form, kind: e.target.value })}>
              <option value="skill">Skill (one agent run)</option>
              <option value="recipe">Recipe (ordered steps)</option>
            </select>
            <input className="input" style={{ flex: 2, minWidth: 200 }} placeholder="Short description" value={form.description} onChange={(e) => setForm({ ...form, description: e.target.value })} />
          </div>
          <textarea
            className="textarea"
            rows={4}
            placeholder={form.kind === "recipe" ? "One step per line — Title: instructions for the agent" : "Instructions for the agent when this skill runs"}
            value={form.prompt}
            onChange={(e) => setForm({ ...form, prompt: e.target.value })}
          />
          <div className="row">
            <span className="grow" />
            <button type="button" className="btn" onClick={() => setShowForm(false)}>Cancel</button>
            <button type="button" className="btn primary" onClick={() => void createCustom()}>Save skill</button>
          </div>
        </div>
      )}

      <div className="tabs" style={{ marginBottom: 14 }}>
        <button type="button" className={`tab ${tab === "installed" ? "active" : ""}`} onClick={() => setTab("installed")}>
          <Sparkles size={13} style={{ verticalAlign: -2, marginRight: 5 }} /> Installed ({installed.length})
        </button>
        <button type="button" className={`tab ${tab === "catalog" ? "active" : ""}`} onClick={() => setTab("catalog")}>
          <BookOpen size={13} style={{ verticalAlign: -2, marginRight: 5 }} /> Catalog ({catalog.length})
        </button>
      </div>

      {tab === "catalog" && (
        <div className="catalog-list" style={{ marginBottom: 20 }}>
          {catalog.map((s) => (
            <div className="catalog-row" key={s.id}>
              <div className="catalog-main">
                <div className="row wrap" style={{ gap: 8 }}>
                  <h3>{s.name}</h3>
                  <span className={`badge ${kindTone(s.kind)}`}>{s.kind}</span>
                </div>
                <p className="catalog-desc">{s.description}</p>
                <div className="catalog-meta">
                  <span className="small muted">by {s.publisher}</span>
                  <span className="small muted">v{s.version}</span>
                </div>
              </div>
              <div className="catalog-actions">
                {s.installed ? (
                  <span className="badge green"><CheckCircle2 size={11} /> installed</span>
                ) : (
                  <button type="button" className="btn primary sm" disabled={busyId === s.id} onClick={() => void install(s.id)}>
                    {busyId === s.id ? <Loader2 size={13} className="spin" /> : <Plus size={13} />} Install
                  </button>
                )}
              </div>
            </div>
          ))}
        </div>
      )}

      {tab === "installed" && (
        <div className="stack" style={{ marginBottom: 22 }}>
          {installed.length === 0 && (
            <div className="card small muted">No skills installed yet. Browse the catalog or create a custom skill.</div>
          )}
          {installed.map((s) => (
            <div key={s.id} className={`card ${selectedId === s.id ? "" : ""}`} style={selectedId === s.id ? { borderColor: "var(--accent)" } : undefined}>
              <div className="row wrap">
                <span className={`badge ${kindTone(s.kind)}`}>{s.kind === "recipe" ? <Workflow size={11} /> : <Sparkles size={11} />} {s.kind}</span>
                <div className="grow min0">
                  <div style={{ fontWeight: 700 }}>{s.name}</div>
                  <div className="small muted">{s.description || "No description"}</div>
                </div>
                {s.source === "custom" && <span className="badge">custom</span>}
                {s.enabled && selectedId !== s.id && (
                  <button type="button" className="btn sm" onClick={() => setSelectedId(s.id)}>Configure run</button>
                )}
                <button type="button" className={`switch ${s.enabled ? "on" : ""}`} title={s.enabled ? "Disable" : "Enable"} onClick={() => void toggle(s)} aria-label="Toggle skill" />
                <button type="button" className="btn ghost icon sm" title="Delete skill" onClick={() => void remove(s)}>
                  <Trash2 size={13} />
                </button>
              </div>
            </div>
          ))}
        </div>
      )}

      {selected && (
        <div className="card stack" style={{ marginBottom: 22 }}>
          <div className="row">
            <strong className="grow">Run “{selected.name}”</strong>
            <span className="small muted">Requires approval when started</span>
          </div>
          {stepsPreview.length > 0 && (
            <ol className="small" style={{ margin: "0 0 0 18px", color: "var(--text-soft)" }}>
              {stepsPreview.map((st, i) => (
                <li key={i}><strong>{st.title}</strong> — {st.prompt}</li>
              ))}
            </ol>
          )}
          <div className="row wrap">
            <select className="select" value={runtime} onChange={(e) => setRuntime(e.target.value)} title="Runtime for this run">
              <option value="opencode">OpenCode</option>
              <option value="claude">Claude Code</option>
              <option value="codex">Codex</option>
            </select>
            <input className="input mono" style={{ width: 220 }} placeholder="Model (optional)" value={model} onChange={(e) => setModel(e.target.value)} />
          </div>
          <textarea
            className="textarea"
            rows={3}
            placeholder={selected.kind === "recipe" ? "Feature request or context to append to every step" : "Optional input appended to the skill prompt"}
            value={input}
            onChange={(e) => setInput(e.target.value)}
          />
          <div className="row">
            <button type="button" className="btn primary" disabled={running || !selected.enabled || !app.activeProject} onClick={() => void execute()}>
              {running ? <Loader2 size={13} className="spin" /> : <Play size={13} />}
              {selected.kind === "recipe" ? "Queue recipe" : "Start skill run"}
            </button>
            {!app.activeProject && <span className="small muted">Pick a workspace project first.</span>}
          </div>
        </div>
      )}

      <div className="section-title" style={{ marginBottom: 8 }}>Recent executions</div>
      {executions.length === 0 && <div className="card small muted">No skill runs yet.</div>}
      <div className="stack">
        {executions.map((e) => (
          <div key={e.id} className="card row">
            <span className={`badge ${e.status === "completed" ? "green" : e.status === "failed" ? "red" : e.status === "running" ? "cyan" : "yellow"}`}>
              {e.status}
            </span>
            <div className="grow min0">
              <div style={{ fontWeight: 600 }}>{names.get(e.skill_id) ?? e.skill_id}</div>
              <div className="small muted">
                {relativeTime(e.started)}
                {e.session_id ? ` · session ${e.session_id.slice(0, 8)}` : ""}
                {e.result && typeof e.result === "object" && "task_ids" in e.result
                  ? ` · ${(e.result as { steps?: number }).steps ?? 0} queued task(s)`
                  : ""}
              </div>
            </div>
            {e.session_id && (
              <button type="button" className="btn sm" onClick={() => app.navigate("agents")}>Open in Agents</button>
            )}
          </div>
        ))}
      </div>
    </div>
  );
}
