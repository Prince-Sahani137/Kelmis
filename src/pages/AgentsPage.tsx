import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  Bot,
  Columns2,
  GitBranch,
  LayoutGrid,
  Loader2,
  Pause,
  Play,
  Plus,
  RefreshCw,
  Send,
  Settings2,
  Square,
  SquareTerminal,
  Trash2,
} from "lucide-react";
import {
  api,
  errorMessage,
  type AgentEvent,
  type AgentSession,
  type AppEvent,
  type Conflict,
  type HarnessInfo,
  type SessionOutput,
  type Worktree,
} from "../lib/api";
import { useApp } from "../lib/ctx";
import { relativeTime } from "../lib/format";
import { Activity } from "../components/Activity";
import { Markdown } from "../components/Markdown";
import { Modal } from "../components/Modal";

type Layout = "single" | "split" | "grid";
const MAX_PANES = 4;
const ACTIVE_STATES = new Set(["starting", "running", "idle", "waiting_approval", "blocked", "stopping"]);

function stateTone(state: string): string {
  if (state === "running" || state === "starting") return "cyan";
  if (state === "completed") return "green";
  if (state === "failed") return "red";
  if (state === "stopped" || state === "idle") return "yellow";
  if (state === "waiting_approval") return "purple";
  return "";
}

const ACTIVITY_KINDS = new Set(["thought", "read", "tool", "write", "command"]);

function parseSessionEvents(events: AppEvent[]): { activity: AgentEvent[]; transcript: string[] } {
  const activity: AgentEvent[] = [];
  const transcript: string[] = [];
  for (const e of events) {
    if (!e.kind.startsWith("agent.") || !e.payload || typeof e.payload !== "object") continue;
    const p = e.payload as Record<string, unknown>;
    const kind = typeof p.kind === "string" ? p.kind.toLowerCase() : "";
    const text = typeof p.text === "string" ? p.text : "";
    const title = typeof p.title === "string" ? p.title : "";
    const detail = typeof p.detail === "string" ? p.detail : "";
    if (kind === "output") {
      if (text) transcript.push(text);
    } else if (ACTIVITY_KINDS.has(kind) || kind === "error") {
      activity.push({ kind: kind as AgentEvent["kind"], title, text, detail });
    }
  }
  return { activity, transcript };
}

function OutputPane({
  session,
  outputs,
  events,
  models,
  harnesses,
  onChanged,
}: {
  session: AgentSession;
  outputs: SessionOutput[];
  events: AppEvent[];
  models: string[];
  harnesses: HarnessInfo[];
  onChanged: () => void;
}) {
  const app = useApp();
  const [followUp, setFollowUp] = useState("");
  const [sending, setSending] = useState(false);
  const [busy, setBusy] = useState(false);
  const bodyRef = useRef<HTMLDivElement>(null);
  const active = ACTIVE_STATES.has(session.state);
  const { activity, transcript } = useMemo(() => parseSessionEvents(events), [events]);
  const stderrLines = useMemo(() => outputs.filter((o) => o.stream === "stderr"), [outputs]);
  const structured = activity.length > 0 || transcript.length > 0;

  useEffect(() => {
    bodyRef.current?.scrollTo({ top: bodyRef.current.scrollHeight });
  }, [outputs.length, events.length]);

  const run = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await fn();
      onChanged();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setBusy(false);
    }
  };

  const sendFollowUp = async () => {
    const text = followUp.trim();
    if (!text) return;
    setSending(true);
    try {
      await api.sendSessionInput(session.id, text);
      setFollowUp("");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setSending(false);
    }
  };

  const resume = async () => {
    try {
      await api.resumeSession(session.id, null);
      onChanged();
      app.toast("Session resumed", "success");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  return (
    <section className="agent-pane">
      <header className="agent-pane-head">
        <div className="agent-pane-title">
          <Bot size={15} />
          <strong>{session.runtime}</strong>
          {session.model && <span className="badge">{session.model}</span>}
          <span className={`badge ${stateTone(session.state)}`}>
            {active && <Loader2 size={10} className="spin" />} {session.state.replace("_", " ")}
          </span>
        </div>
        <div className="agent-pane-actions">
          {session.worktree_id && (
            <span className="badge purple" title={session.workspace}>
              <GitBranch size={11} /> worktree
            </span>
          )}
          {active ? (
            <>
              <button type="button" className="btn ghost sm" title="Send interrupt (SIGINT)" disabled={busy}
                onClick={() => void run(() => api.interruptSession(session.id))}>
                <Pause size={12} /> Interrupt
              </button>
              <button type="button" className="btn danger sm" title="Stop this agent" disabled={busy}
                onClick={() => void run(() => api.stopSession(session.id))}>
                <Square size={12} /> Stop
              </button>
            </>
          ) : (
            <button type="button" className="btn sm" title="Resume as a new process in the same session lineage" disabled={busy}
              onClick={() => void resume()}>
              <Play size={12} /> Resume
            </button>
          )}
        </div>
      </header>
      <div className="agent-pane-meta small muted">
        <span className="mono truncate" title={session.workspace}>{session.workspace.split("/").slice(-2).join("/")}</span>
        <span>pid {session.pid || "—"}</span>
        <span>{relativeTime(session.last_active || session.created)}</span>
      </div>
      <div className="agent-pane-prompt small">{session.prompt}</div>
      <div className="agent-pane-output" ref={bodyRef}>
        {structured && <Activity events={activity} live={active} />}
        {transcript.length > 0 && (
          <div className="agent-transcript">
            <Markdown>{transcript.join("\n")}</Markdown>
          </div>
        )}
        {stderrLines.map((o) => (
          <div key={o.id} className={`agent-line ${o.stream}`}>{o.text}</div>
        ))}
        {!structured && stderrLines.length === 0 && outputs.length === 0 && (
          <div className="small muted" style={{ padding: 12 }}>
            {active ? "Waiting for output…" : "No output recorded for this session."}
          </div>
        )}
        {!structured && outputs.some((o) => o.stream !== "stderr") && (
          <div className="agent-raw-lines">
            {outputs.map((o) => (
              <div key={o.id} className={`agent-line ${o.stream}`}>{o.text}</div>
            ))}
          </div>
        )}
        {structured && outputs.length > 0 && (
          <details className="agent-raw">
            <summary className="small muted">Raw output ({outputs.length} lines)</summary>
            {outputs.map((o) => (
              <div key={o.id} className={`agent-line ${o.stream}`}>{o.text}</div>
            ))}
          </details>
        )}
      </div>
      <div className="agent-pane-input">
        <input
          className="input sm"
          placeholder={active ? "Send follow-up input to this agent (stdin)…" : "Session ended — use Resume to continue"}
          value={followUp}
          disabled={!active}
          onChange={(e) => setFollowUp(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              void sendFollowUp();
            }
          }}
        />
        <button type="button" className="btn sm primary" disabled={!active || sending || !followUp.trim()} onClick={() => void sendFollowUp()}>
          {sending ? <Loader2 size={12} className="spin" /> : <Send size={12} />} Send
        </button>
      </div>
      <div className="agent-pane-foot small muted">
        <span>{harnesses.find((h) => h.id === session.runtime)?.label ?? session.runtime}</span>
        {session.model && models.length > 0 && <span>· {session.model}</span>}
        <span>· {session.permission_profile || "standard"}</span>
      </div>
    </section>
  );
}

export function AgentsPage() {
  const app = useApp();
  const projectId = app.activeProject?.id ?? "";
  const [harnesses, setHarnesses] = useState<HarnessInfo[]>([]);
  const [sessions, setSessions] = useState<AgentSession[]>([]);
  const [outputs, setOutputs] = useState<Record<string, SessionOutput[]>>({});
  const [eventsBySession, setEventsBySession] = useState<Record<string, AppEvent[]>>({});
  const [paneIds, setPaneIds] = useState<string[]>([]);
  const [layout, setLayout] = useState<Layout>("single");
  const [runtime, setRuntime] = useState("opencode");
  const [model, setModel] = useState("");
  const [prompt, setPrompt] = useState(() => sessionStorage.getItem("kelmis.prompt") ?? sessionStorage.getItem("nivora.prompt") ?? "");
  const [permissionProfile, setPermissionProfile] = useState("standard");
  const [mcpAccess, setMcpAccess] = useState("inherit");
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [opencodeModels, setOpencodeModels] = useState<string[]>([]);
  const [harnessModal, setHarnessModal] = useState(false);
  const [paths, setPaths] = useState<Record<string, string>>({});
  const [worktrees, setWorktrees] = useState<Worktree[]>([]);
  const [conflicts, setConflicts] = useState<Conflict[]>([]);
  const [branchDraft, setBranchDraft] = useState("");
  const [worktreeSession, setWorktreeSession] = useState("");
  const [showWorktrees, setShowWorktrees] = useState(false);
  const outputsRef = useRef(outputs);
  outputsRef.current = outputs;

  const fail = useCallback((e: unknown) => setError(errorMessage(e)), []);

  const refreshSessions = useCallback(async () => {
    try {
      const list = await api.listSessions(projectId || null, 100);
      setSessions(list);
      setPaneIds((prev) => {
        const valid = prev.filter((id) => list.some((s) => s.id === id));
        if (valid.length > 0) return valid;
        const active = list.filter((s) => ACTIVE_STATES.has(s.state)).slice(0, 1);
        return active.length ? active.map((s) => s.id) : list.slice(0, 1).map((s) => s.id);
      });
    } catch (e) {
      fail(e);
    }
  }, [projectId, fail]);

  const refreshHarnesses = useCallback(async () => {
    try {
      const list = await api.detectHarnesses();
      setHarnesses(list);
      setRuntime((cur) => (list.find((h) => h.id === cur)?.found ? cur : list.find((h) => h.found)?.id ?? cur));
    } catch (e) {
      fail(e);
    }
  }, [fail]);

  const refreshWorktrees = useCallback(async () => {
    if (!projectId) return;
    try {
      const [list, found] = await Promise.all([
        api.listWorktrees(projectId),
        api.listConflicts(projectId).catch(() => [] as Conflict[]),
      ]);
      setWorktrees(list);
      setConflicts(found.filter((c) => !c.resolved));
    } catch (e) {
      fail(e);
    }
  }, [projectId, fail]);

  const loadOutput = useCallback(async (id: string) => {
    try {
      const rows = await api.sessionOutput(id, 400);
      setOutputs((prev) => ({ ...prev, [id]: rows }));
      const evs = await api.sessionEvents(id, 0, 200);
      setEventsBySession((prev) => ({ ...prev, [id]: evs }));
    } catch {
      // session may have been deleted; pane will simply show empty
    }
  }, []);

  useEffect(() => {
    void refreshHarnesses();
    void refreshSessions();
    void refreshWorktrees();
    api.fetchModels("opencode").then(() => api.listProviders()).then((ps) => {
      const oc = ps.find((p) => p.id === "opencode");
      if (oc) setOpencodeModels(oc.models);
    }).catch(() => {});
    if (prompt) sessionStorage.removeItem("kelmis.prompt");
  }, [refreshHarnesses, refreshSessions, refreshWorktrees]);

  // Load persisted output for every open pane.
  useEffect(() => {
    for (const id of paneIds) {
      if (!outputsRef.current[id]) void loadOutput(id);
    }
  }, [paneIds, loadOutput]);

  // Live session updates arrive through the shared Kelmis event bus.
  useEffect(() => {
    const offs: Array<() => void> = [];
    let dead = false;
    const keep = (off: () => void) => (dead ? off() : void offs.push(off));
    (async () => {
      keep(
        await listen<AppEvent>("kelmis-event", (ev) => {
          const e = ev.payload;
          if (!e || typeof e !== "object") return;
          const sid = e.session_id;
          if (!sid) return;
          if ((e.kind === "agent.output" || e.kind === "terminal.output") && e.payload && typeof e.payload === "object") {
            const p = e.payload as { stream?: string; text?: string };
            if (typeof p.text === "string") {
              setOutputs((prev) => {
                const cur = prev[sid] ?? [];
                const next = [...cur, { id: e.seq + Math.random(), session_id: sid, ts: e.ts, stream: p.stream ?? "stdout", text: p.text! }];
                if (next.length > 600) next.splice(0, next.length - 600);
                return { ...prev, [sid]: next };
              });
              setSessions((prev) => prev.map((s) => (s.id === sid ? { ...s, state: "running", last_active: e.ts } : s)));
            }
          } else if (e.kind.startsWith("agent.") || e.kind.startsWith("verification.") || e.kind.startsWith("worktree.")) {
            setEventsBySession((prev) => {
              const cur = prev[sid] ?? [];
              if (cur.some((x) => x.seq === e.seq)) return prev;
              return { ...prev, [sid]: [...cur.slice(-199), e] };
            });
            if (e.kind === "agent.completed" || e.kind === "agent.stopped" || e.kind === "agent.error" || e.kind === "agent.started") {
              void refreshSessions();
            }
          }
        }),
      );
    })();
    return () => {
      dead = true;
      offs.forEach((off) => off());
    };
  }, [refreshSessions]);

  // Light polling keeps state badges accurate even if an event is missed.
  useEffect(() => {
    if (!projectId) return;
    const timer = window.setInterval(() => {
      void refreshSessions();
    }, 5000);
    return () => window.clearInterval(timer);
  }, [projectId, refreshSessions]);

  const selectedHarness = useMemo(() => harnesses.find((h) => h.id === runtime), [harnesses, runtime]);
  const modelOptions = runtime === "opencode" ? opencodeModels : [];

  const start = async () => {
    setError(null);
    if (!app.activeProject) {
      setError("Select a workspace project first — agents run inside the active workspace.");
      return;
    }
    if (!prompt.trim()) {
      setError("Write a prompt for the agent first.");
      return;
    }
    if (!selectedHarness?.found) {
      setError(`${selectedHarness?.label ?? runtime} is not installed. Set its executable path first.`);
      return;
    }
    setStarting(true);
    try {
      const session = await api.startSession({
        project_id: app.activeProject.id,
        workspace: app.activeProject.path,
        runtime,
        model: model.trim(),
        prompt: prompt.trim(),
        permission_profile: permissionProfile,
        mcp_access: mcpAccess,
      });
      setPrompt("");
      setSessions((prev) => [session, ...prev]);
      setPaneIds((prev) => {
        const next = [session.id, ...prev.filter((id) => id !== session.id)];
        return next.slice(0, MAX_PANES);
      });
      setOutputs((prev) => ({ ...prev, [session.id]: [] }));
      app.toast(`${selectedHarness.label} session started`, "success");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setStarting(false);
    }
  };

  const togglePane = (id: string) => {
    setPaneIds((prev) => {
      if (prev.includes(id)) {
        if (prev.length === 1) return prev;
        return prev.filter((x) => x !== id);
      }
      return [...prev, id].slice(-MAX_PANES);
    });
  };

  const stopAll = async () => {
    try {
      const n = await api.stopAllSessions();
      app.toast(`Stopped ${n} active session${n === 1 ? "" : "s"}`, "info");
      await refreshSessions();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const savePaths = async () => {
    try {
      let list: HarnessInfo[] = harnesses;
      for (const h of harnesses) {
        const entry = paths[h.id];
        if (entry !== undefined && entry !== h.path) {
          list = await api.setHarnessPath(h.id, entry);
        }
      }
      setHarnesses(list);
      setHarnessModal(false);
      app.toast("Agent runtime paths saved", "success");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const createWorktree = async () => {
    if (!projectId || !branchDraft.trim()) return;
    try {
      const wt = await api.createWorktree(projectId, branchDraft.trim(), "HEAD");
      setBranchDraft("");
      setWorktrees((prev) => [wt, ...prev]);
      app.toast(`Worktree created on ${wt.branch}`, "success");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const launchInWorktree = async (wt: Worktree) => {
    if (!wt.session_id) return;
    // A worktree session always starts from the main workspace prompt form.
    setPaneIds([wt.session_id]);
    void loadOutput(wt.session_id);
    app.toast("Worktree session opened", "info");
  };

  const panes = paneIds.map((id) => sessions.find((s) => s.id === id)).filter(Boolean) as AgentSession[];

  if (!projectId) {
    return (
      <div className="page">
        <div className="empty-state">
          <Bot size={30} />
          <h3>No workspace selected</h3>
          <p>Add and select a project folder first. Agents run only inside a registered workspace.</p>
          <button type="button" className="btn primary" onClick={() => app.navigate("settings")}>Open settings</button>
        </div>
      </div>
    );
  }

  return (
    <div className="agents-workspace">
      <aside className="agents-side">
        <div className="row" style={{ justifyContent: "space-between" }}>
          <div>
            <div className="section-title">Agent sessions</div>
            <div className="small muted">Run multiple agents at once, side by side.</div>
          </div>
          <button type="button" className="btn ghost icon sm" title="Refresh sessions" onClick={() => void refreshSessions()}>
            <RefreshCw size={14} />
          </button>
        </div>

        <div className="agents-runtime-row">
          {harnesses.map((h) => (
            <button
              key={h.id}
              type="button"
              className={`runtime-chip ${runtime === h.id ? "active" : ""} ${h.found ? "" : "missing"}`}
              title={h.found ? `${h.label} · ${h.version || h.path}` : `${h.label} not found`}
              onClick={() => setRuntime(h.id)}
            >
              <span className={`dot ${h.found ? "done" : ""}`} />
              {h.label}
            </button>
          ))}
          <button type="button" className="btn ghost icon sm" title="Configure runtime paths" onClick={() => {
            setPaths(Object.fromEntries(harnesses.map((h) => [h.id, h.path])));
            setHarnessModal(true);
          }}>
            <Settings2 size={13} />
          </button>
        </div>

        <div className="session-form">
          <div className="row">
            <select className="select sm" value={permissionProfile} onChange={(e) => setPermissionProfile(e.target.value)} title="Permission profile">
              <option value="standard">standard permissions</option>
              <option value="read_only">read-only (where supported)</option>
            </select>
            <select className="select sm" value={mcpAccess} onChange={(e) => setMcpAccess(e.target.value)} title="MCP access">
              <option value="inherit">MCP: inherit config</option>
              <option value="none">MCP: disabled (Claude)</option>
            </select>
          </div>
          <div className="row">
            <input
              className="input sm grow mono"
              list={`models-${runtime}`}
              placeholder={selectedHarness?.model_hint || "Model (optional)"}
              value={model}
              onChange={(e) => setModel(e.target.value)}
            />
            <datalist id={`models-${runtime}`}>
              {modelOptions.map((m) => <option key={m} value={m} />)}
            </datalist>
          </div>
          <textarea
            className="textarea"
            rows={3}
            placeholder="What should this agent work on?"
            value={prompt}
            onChange={(e) => setPrompt(e.target.value)}
          />
          <div className="row">
            <button type="button" className="btn primary grow" disabled={starting || !prompt.trim()} onClick={() => void start()}>
              {starting ? <Loader2 size={13} className="spin" /> : <Plus size={13} />} Start session
            </button>
            <button type="button" className="btn danger" title="Emergency stop: kill every active agent session" onClick={() => void stopAll()}>
              <Square size={12} /> Stop all
            </button>
          </div>
          {error && (
            <div className="banner error small">
              <AlertTriangle size={13} />
              <span className="grow">{error}</span>
              <button type="button" className="btn ghost sm" onClick={() => setError(null)}>×</button>
            </div>
          )}
        </div>

        <div className="session-list">
          {sessions.length === 0 && <p className="small muted" style={{ padding: 6 }}>No sessions yet. Start one above.</p>}
          {sessions.map((s) => (
            <div
              key={s.id}
              className={`session-row ${paneIds.includes(s.id) ? "active" : ""}`}
              onClick={() => togglePane(s.id)}
              role="button"
              tabIndex={0}
              onKeyDown={(e) => e.key === "Enter" && togglePane(s.id)}
              title="Click to open/close this session pane"
            >
              <span className={`dot ${ACTIVE_STATES.has(s.state) ? "working" : "done"}`} />
              <div className="grow min0">
                <div className="session-row-title truncate">{s.prompt || "(no prompt)"}</div>
                <div className="small muted">
                  {s.runtime} · {s.state.replace("_", " ")} · {relativeTime(s.last_active || s.created)}
                </div>
              </div>
              {paneIds.includes(s.id) && <span className="badge cyan">pane</span>}
            </div>
          ))}
        </div>

        <div className="worktree-box">
          <button type="button" className="row" style={{ width: "100%", background: "none", border: 0, padding: 0, justifyContent: "space-between" }} onClick={() => setShowWorktrees((v) => !v)}>
            <span className="section-title"><GitBranch size={13} /> Isolated worktrees ({worktrees.length})</span>
            <span className="small muted">{showWorktrees ? "hide" : "show"}</span>
          </button>
          {showWorktrees && (
            <div className="stack" style={{ marginTop: 8 }}>
              <div className="row">
                <input className="input sm grow" placeholder="new branch name" value={branchDraft} onChange={(e) => setBranchDraft(e.target.value)} />
                <button type="button" className="btn sm" disabled={!branchDraft.trim()} onClick={() => void createWorktree()}>Create</button>
              </div>
              <div className="row">
                <select className="select sm grow" value={worktreeSession} onChange={(e) => setWorktreeSession(e.target.value)}>
                  <option value="">Assign worktree to session…</option>
                  {sessions.map((s) => <option key={s.id} value={s.id}>{s.runtime} · {s.prompt.slice(0, 30)}</option>)}
                </select>
                <button type="button" className="btn sm" disabled={!worktrees.length || !worktreeSession}
                  onClick={() => {
                    const wt = worktrees[worktrees.length - 1];
                    if (wt && worktreeSession) void api.assignWorktree(wt.id, worktreeSession).then(() => { void refreshWorktrees(); void refreshSessions(); }).catch((e) => app.toast(errorMessage(e), "error"));
                  }}>
                  Assign
                </button>
              </div>
              {conflicts.length > 0 && (
                <div className="banner error small">{conflicts.length} file conflict(s) detected between worktrees.</div>
              )}
              <button type="button" className="btn sm" onClick={() => void api.detectConflicts(projectId).then(() => refreshWorktrees()).catch((e) => app.toast(errorMessage(e), "error"))}>
                Detect conflicts
              </button>
              {worktrees.map((wt) => (
                <div key={wt.id} className="worktree-row">
                  <div className="grow min0">
                    <div className="small truncate"><GitBranch size={11} /> {wt.branch}</div>
                    <div className="small muted truncate mono" title={wt.path}>{wt.path.split("/").slice(-2).join("/")}</div>
                  </div>
                  <button type="button" className="btn ghost sm" title="Open this worktree in a pane" disabled={!wt.session_id} onClick={() => void launchInWorktree(wt)}><SquareTerminal size={12} /></button>
                  <button type="button" className="btn ghost sm" title="Remove worktree" onClick={() => void api.removeWorktree(wt.id).then(() => refreshWorktrees()).catch((e) => app.toast(errorMessage(e), "error"))}><Trash2 size={12} /></button>
                </div>
              ))}
            </div>
          )}
        </div>
      </aside>

      <main className="agents-main">
        <div className="agents-toolbar">
          <div className="row">
            <span className="section-title">Live panes</span>
            <span className="small muted">{panes.length}/{MAX_PANES} open · click a session on the left to attach</span>
          </div>
          <div className="row">
            <button type="button" className={`btn sm ${layout === "single" ? "primary" : ""}`} onClick={() => setLayout("single")} title="Single pane"><Columns2 size={13} /> 1</button>
            <button type="button" className={`btn sm ${layout === "split" ? "primary" : ""}`} onClick={() => setLayout("split")} title="Side-by-side split"><Columns2 size={13} /> 2</button>
            <button type="button" className={`btn sm ${layout === "grid" ? "primary" : ""}`} onClick={() => setLayout("grid")} title="Four-pane grid"><LayoutGrid size={13} /> 4</button>
          </div>
        </div>

        {panes.length === 0 ? (
          <div className="empty-state">
            <Bot size={30} />
            <h3>No agent attached</h3>
            <p>Start a session or click one in the left list to open its live stream in a pane.</p>
          </div>
        ) : (
          <div className={`agent-panes layout-${layout} ${panes.length === 1 ? "one" : panes.length === 2 ? "two" : "many"}`}>
            {panes.map((s) => (
              <OutputPane
                key={s.id}
                session={s}
                outputs={outputs[s.id] ?? []}
                events={eventsBySession[s.id] ?? []}
                models={modelOptions}
                harnesses={harnesses}
                onChanged={() => void refreshSessions()}
              />
            ))}
          </div>
        )}

      </main>

      {harnessModal && (
        <Modal
          title="Coding runtime executables"
          onClose={() => setHarnessModal(false)}
          footer={<button type="button" className="btn primary" onClick={() => void savePaths()}>Save paths</button>}
        >
          <p className="small muted">
            Kelmis detects OpenCode, Claude Code and Codex on PATH. If a runtime lives somewhere else, point to its binary here.
            Agents run inside the workspace with their own permission system — Kelmis never adds auto-approval flags.
          </p>
          {harnesses.map((h) => (
            <div key={h.id} className="field" style={{ marginTop: 10 }}>
              <label className="row" style={{ justifyContent: "space-between" }}>
                <span>{h.label}</span>
                <span className={`badge ${h.found ? "green" : "yellow"}`}>{h.found ? h.version || "installed" : "not found"}</span>
              </label>
              <input
                className="input sm mono"
                placeholder={h.executable}
                value={paths[h.id] ?? ""}
                onChange={(e) => setPaths((prev) => ({ ...prev, [h.id]: e.target.value }))}
              />
            </div>
          ))}
        </Modal>
      )}
    </div>
  );
}
