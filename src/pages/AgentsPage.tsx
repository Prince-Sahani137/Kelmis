import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  Bot,
  Brain,
  CheckCircle2,
  Eye,
  Info,
  Loader2,
  MessageSquare,
  Pencil,
  Play,
  RefreshCw,
  Square,
  Terminal,
  Trash2,
  Wrench,
} from "lucide-react";
import {
  api,
  errorMessage,
  type AgentDonePayload,
  type AgentEvent,
  type AgentEventKind,
  type AgentEventPayload,
  type AgentRun,
  type HarnessInfo,
} from "../lib/api";
import { useApp } from "../lib/ctx";
import { formatDate, relativeTime } from "../lib/format";
import { Modal } from "../components/Modal";

function parseEvents(run: AgentRun): AgentEvent[] {
  try {
    const parsed = JSON.parse(run.events_json);
    return Array.isArray(parsed) ? (parsed as AgentEvent[]) : [];
  } catch {
    return [];
  }
}

function statusBadge(status: string) {
  switch (status) {
    case "running":
      return <span className="badge cyan"><Loader2 size={11} className="spin" /> running</span>;
    case "done":
      return <span className="badge green"><CheckCircle2 size={11} /> done</span>;
    case "stopped":
      return <span className="badge yellow">stopped</span>;
    case "error":
      return <span className="badge red"><AlertTriangle size={11} /> error</span>;
    default:
      return <span className="badge">{status}</span>;
  }
}

function EventIcon({ kind }: { kind: AgentEventKind }) {
  switch (kind) {
    case "thought":
      return <Brain size={14} />;
    case "read":
      return <Eye size={14} />;
    case "write":
      return <Pencil size={14} />;
    case "command":
      return <Terminal size={14} />;
    case "tool":
      return <Wrench size={14} />;
    case "output":
      return <MessageSquare size={14} />;
    case "error":
      return <AlertTriangle size={14} />;
    default:
      return <Info size={14} />;
  }
}

function EventRow({ event }: { event: AgentEvent }) {
  const [expanded, setExpanded] = useState(false);
  const [showDetail, setShowDetail] = useState(false);
  const long = event.text.length > 420 || event.text.split("\n").length > 6;
  const label = event.title || event.kind;
  return (
    <div className={`event ${event.kind}`}>
      <div className="ev-icon"><EventIcon kind={event.kind} /></div>
      <div className="ev-body">
        <div className="ev-title">{label}</div>
        {event.text && (
          <div className={`ev-text ${long && !expanded ? "clamped" : ""}`}>{event.text}</div>
        )}
        {long && (
          <button type="button" className="ev-toggle" onClick={() => setExpanded((v) => !v)}>
            {expanded ? "Show less" : "Show more"}
          </button>
        )}
        {event.detail && (
          <>
            <button type="button" className="ev-toggle" onClick={() => setShowDetail((v) => !v)}>
              {showDetail ? "Hide details" : "Show details"}
            </button>
            {showDetail && <div className="ev-detail">{event.detail}</div>}
          </>
        )}
      </div>
    </div>
  );
}

export function AgentsPage() {
  const app = useApp();
  const [harnesses, setHarnesses] = useState<HarnessInfo[]>([]);
  const [runs, setRuns] = useState<AgentRun[]>([]);
  const [eventsByRun, setEventsByRun] = useState<Record<string, AgentEvent[]>>({});
  const [selectedRunId, setSelectedRunId] = useState<string | null>(null);
  const [harnessId, setHarnessId] = useState("opencode");
  const [models, setModels] = useState<Record<string, string>>(() => {
    try {
      return JSON.parse(localStorage.getItem("nivora.agent.models") ?? "{}") as Record<string, string>;
    } catch {
      return {};
    }
  });
  const [prompt, setPrompt] = useState(() => sessionStorage.getItem("nivora.prompt") ?? "");
  useEffect(() => sessionStorage.removeItem("nivora.prompt"), [prompt]);
  const [confirm, setConfirm] = useState<{ harness: HarnessInfo; prompt: string; model: string } | null>(null);
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [editingPath, setEditingPath] = useState<string | null>(null);
  const [pathDraft, setPathDraft] = useState("");
  const [detecting, setDetecting] = useState(false);

  const selectedRunIdRef = useRef<string | null>(null);
  selectedRunIdRef.current = selectedRunId;
  const streamRef = useRef<HTMLDivElement>(null);
  const stickToBottomRef = useRef(true);

  const refreshHarnesses = useCallback(async () => {
    setDetecting(true);
    try {
      const list = await api.detectHarnesses();
      setHarnesses(list);
      setHarnessId((cur) => {
        const current = list.find((h) => h.id === cur);
        if (current?.found) return cur;
        return list.find((h) => h.found)?.id ?? cur;
      });
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setDetecting(false);
    }
  }, []);

  const refreshRuns = useCallback(async () => {
    try {
      const list = await api.listAgentRuns(60);
      setRuns(list);
    } catch (e) {
      setError(errorMessage(e));
    }
  }, []);

  useEffect(() => {
    void refreshHarnesses();
    void refreshRuns();
  }, [refreshHarnesses, refreshRuns]);

  // Agent events are streamed live from the Rust side; each run keeps its own event list.
  useEffect(() => {
    const unlisteners: Array<() => void> = [];
    let dead = false;
    // StrictMode unmounts before listen() resolves, so late ones hang up right away
    const keep = (off: () => void) => (dead ? off() : void unlisteners.push(off));
    (async () => {
      keep(
        await listen<AgentEventPayload>("agent-event", (ev) => {
          const { run_id, event } = ev.payload;
          setEventsByRun((prev) => {
            const list = prev[run_id] ?? [];
            const next = [...list, event];
            if (next.length > 600) next.splice(0, next.length - 600);
            return { ...prev, [run_id]: next };
          });
          setRuns((prev) =>
            prev.map((r) => (r.id === run_id ? { ...r, status: "running", updated: Date.now() } : r)),
          );
        }),
      );
      keep(
        await listen<AgentDonePayload>("agent-done", (ev) => {
          const { run_id, status } = ev.payload;
          setRuns((prev) => prev.map((r) => (r.id === run_id ? { ...r, status, updated: Date.now() } : r)));
          void (async () => {
            try {
              const fresh = await api.getAgentRun(run_id);
              if (fresh) {
                setRuns((prev) => prev.map((r) => (r.id === run_id ? fresh : r)));
                setEventsByRun((prev) => {
                  const live = prev[run_id];
                  if (!live || live.length === 0) return { ...prev, [run_id]: parseEvents(fresh) };
                  return prev;
                });
              }
            } catch {
              // keep the live state
            }
          })();
        }),
      );
    })();
    return () => {
      unlisteners.forEach((u) => u());
      dead = true;
    };
  }, []);

  const selectedRun = useMemo(() => runs.find((r) => r.id === selectedRunId) ?? null, [runs, selectedRunId]);

  const selectRun = (run: AgentRun) => {
    setSelectedRunId(run.id);
    setEventsByRun((prev) => {
      if (prev[run.id] && prev[run.id].length > 0) return prev;
      return { ...prev, [run.id]: parseEvents(run) };
    });
  };

  const selectedEvents = selectedRunId ? eventsByRun[selectedRunId] ?? [] : [];

  useEffect(() => {
    if (stickToBottomRef.current && streamRef.current) {
      streamRef.current.scrollTop = streamRef.current.scrollHeight;
    }
  }, [selectedEvents.length, selectedRunId]);

  const [openModels, setOpenModels] = useState<string[]>([]);
  const [freeOnly, setFreeOnly] = useState(false);
  useEffect(() => {
    invoke<string[]>("opencode_models").then(setOpenModels).catch((e) => app.toast(errorMessage(e), "error"));
  }, []);
  const selectedHarness = harnesses.find((h) => h.id === harnessId) ?? null;
  const model = models[harnessId] ?? "";

  const setModel = (value: string) => {
    setModels((prev) => {
      const next = { ...prev, [harnessId]: value };
      try {
        localStorage.setItem("nivora.agent.models", JSON.stringify(next));
      } catch {
        // ignore
      }
      return next;
    });
  };

  const requestStart = () => {
    setError(null);
    if (!app.activeProject) {
      setError("Add and select a workspace first — agents run inside the active workspace.");
      return;
    }
    if (!selectedHarness || !selectedHarness.found) {
      setError("Select an installed harness first.");
      return;
    }
    if (!prompt.trim()) {
      setError("Write a prompt for the agent first.");
      return;
    }
    setConfirm({ harness: selectedHarness, prompt: prompt.trim(), model });
  };

  const startRun = async () => {
    if (!confirm || !app.activeProject) return;
    setStarting(true);
    setError(null);
    try {
      const run = await api.startAgentRun({
        harness: confirm.harness.id,
        workspace: app.activeProject.path,
        prompt: confirm.prompt,
        model: confirm.model,
      });
      setRuns((prev) => [run, ...prev]);
      setEventsByRun((prev) => ({ ...prev, [run.id]: [] }));
      setSelectedRunId(run.id);
      setPrompt("");
      setConfirm(null);
    } catch (e) {
      setError(errorMessage(e));
      setConfirm(null);
    } finally {
      setStarting(false);
    }
  };

  const stopRun = async (id: string) => {
    try {
      await api.stopAgentRun(id);
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const deleteRun = async (id: string) => {
    try {
      await api.deleteAgentRun(id);
      setRuns((prev) => prev.filter((r) => r.id !== id));
      setEventsByRun((prev) => {
        const next = { ...prev };
        delete next[id];
        return next;
      });
      if (selectedRunIdRef.current === id) setSelectedRunId(null);
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const savePath = async (id: string) => {
    try {
      const list = await api.setHarnessPath(id, pathDraft);
      setHarnesses(list);
      setEditingPath(null);
      app.toast(pathDraft.trim() ? "Executable path saved" : "Executable path cleared", "success");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  return (
    <div className="page no-pad" style={{ padding: "18px 20px" }}>
      <div className="agents-grid">
        <div className="agents-left">
          <div className="row" style={{ justifyContent: "space-between" }}>
            <div>
              <div style={{ fontWeight: 700, fontSize: 15 }}>Agent harnesses</div>
              <div className="small muted">External CLIs, run only when you approve.</div>
            </div>
            <button type="button" className="btn ghost icon sm" onClick={() => void refreshHarnesses()} title="Re-detect harnesses">
              <RefreshCw size={14} className={detecting ? "spin" : ""} />
            </button>
          </div>

          {harnesses.map((h) => (
            <div
              key={h.id}
              className={`harness-card ${h.id === harnessId ? "selected" : ""}`}
              onClick={() => h.found && setHarnessId(h.id)}
              style={{ cursor: h.found ? "pointer" : "default" }}
            >
              <div className="hc-head">
                <Bot size={15} style={{ color: h.found ? "var(--accent-2)" : "var(--muted)" }} />
                <span className="hc-name grow">{h.label}</span>
                {h.found ? <span className="badge green">installed</span> : <span className="badge">not found</span>}
              </div>
              <div className="hc-meta">
                {h.found ? (
                  <>
                    {h.version && <span>{h.version} · </span>}
                    <span className="mono">{h.path}</span>
                  </>
                ) : (
                  <span>
                    <span className="mono">{h.executable}</span> is not on PATH. Install it or set a custom executable path.
                  </span>
                )}
              </div>
              {editingPath === h.id ? (
                <div className="row" style={{ marginTop: 8 }} onClick={(e) => e.stopPropagation()}>
                  <input
                    className="input sm mono grow"
                    placeholder="/path/to/executable"
                    value={pathDraft}
                    onChange={(e) => setPathDraft(e.target.value)}
                    autoFocus
                  />
                  <button type="button" className="btn sm primary" onClick={() => void savePath(h.id)}>Save</button>
                  <button type="button" className="btn sm ghost" onClick={() => setEditingPath(null)}>Cancel</button>
                </div>
              ) : (
                <button
                  type="button"
                  className="btn ghost sm"
                  style={{ marginTop: 6, paddingLeft: 0 }}
                  onClick={(e) => {
                    e.stopPropagation();
                    setEditingPath(h.id);
                    setPathDraft(h.path);
                  }}
                >
                  <Pencil size={12} /> Set executable path
                </button>
              )}
            </div>
          ))}

          <div className="card" style={{ display: "flex", flexDirection: "column", gap: 9 }}>
            <div style={{ fontWeight: 700, fontSize: 14 }}>New run</div>
            <div className="small muted">
              {selectedHarness?.found
                ? `Runs ${selectedHarness.label} in ${app.activeProject?.path ?? "no workspace"}`
                : "Select an installed harness above."}
            </div>
            <div className="field">
              <label>Model (optional)</label>
              {harnessId === "opencode" && openModels.length > 0 ? (
                <>
                  <label className="small muted">
                    <input type="checkbox" checked={freeOnly} onChange={(e) => setFreeOnly(e.target.checked)} /> Free only
                  </label>
                  <select className="select sm mono" value={model} onChange={(e) => setModel(e.target.value)}>
                    <option value="">OpenCode default</option>
                    {openModels.filter((m) => !freeOnly || /[-:]free$/.test(m)).map((m) => <option key={m}>{m}</option>)}
                  </select>
                </>
              ) : (
              <input
                className="input sm mono"
                placeholder={selectedHarness?.model_hint ?? "model"}
                value={model}
                onChange={(e) => setModel(e.target.value)}
              />
              )}
            </div>
            <div className="field">
              <label>Prompt</label>
              <textarea
                className="textarea"
                style={{ minHeight: 96 }}
                placeholder="Describe the task for the agent…"
                value={prompt}
                onChange={(e) => setPrompt(e.target.value)}
              />
            </div>
            {error && <div className="banner error small">{error}</div>}
            <button
              type="button"
              className="btn primary"
              onClick={requestStart}
              disabled={!selectedHarness?.found || !prompt.trim() || !app.activeProject}
            >
              <Play size={14} /> Start run…
            </button>
            <div className="small muted">
              Nivora never adds auto-approval flags. The CLI's own permission settings apply.
            </div>
          </div>

          <div className="row" style={{ justifyContent: "space-between", marginTop: 2 }}>
            <div style={{ fontWeight: 700, fontSize: 14 }}>Runs</div>
            <span className="small muted">{runs.length}</span>
          </div>
          <div className="run-list" style={{ minHeight: 120 }}>
            {runs.length === 0 && <div className="small muted" style={{ padding: "4px 2px" }}>No agent runs yet.</div>}
            {runs.map((run) => (
              <div
                key={run.id}
                className={`run-item ${run.id === selectedRunId ? "active" : ""}`}
                onClick={() => selectRun(run)}
                role="button"
                tabIndex={0}
                onKeyDown={(e) => e.key === "Enter" && selectRun(run)}
              >
                <div className="ri-main">
                  <div className="ri-prompt">{run.prompt}</div>
                  <div className="ri-meta">
                    {run.harness} · {relativeTime(run.updated)}
                  </div>
                </div>
                {statusBadge(run.status)}
              </div>
            ))}
          </div>
        </div>

        <div className="agents-right">
          {!selectedRun ? (
            <div className="run-detail">
              <div className="empty-state">
                <Bot size={34} style={{ color: "var(--accent)" }} />
                <h3>Watch your agents think</h3>
                <p>
                  Start a run to see thoughts, file reads, tool calls, commands and output stream in real time.
                  You can run several agents at once and stop any of them.
                </p>
              </div>
            </div>
          ) : (
            <div className="run-detail">
              <div className="run-detail-head">
                <span className="badge purple">{selectedRun.harness}</span>
                {statusBadge(selectedRun.status)}
                {selectedRun.model && <span className="badge mono">{selectedRun.model}</span>}
                <span className="small muted truncate" style={{ maxWidth: 280 }} title={selectedRun.workspace}>
                  {selectedRun.workspace}
                </span>
                <span className="small muted">{formatDate(selectedRun.created)}</span>
                <span className="grow" />
                {selectedRun.status === "running" && (
                  <button type="button" className="btn danger sm" onClick={() => void stopRun(selectedRun.id)}>
                    <Square size={12} /> Stop
                  </button>
                )}
                <button type="button" className="btn ghost icon sm" title="Delete run" onClick={() => void deleteRun(selectedRun.id)}>
                  <Trash2 size={14} />
                </button>
              </div>
              <div className="run-detail-prompt">{selectedRun.prompt}</div>
              <div
                className="event-stream"
                ref={streamRef}
                onScroll={(e) => {
                  const el = e.currentTarget;
                  stickToBottomRef.current = el.scrollHeight - el.scrollTop - el.clientHeight < 60;
                }}
              >
                {selectedEvents.length === 0 && (
                  <div className="small muted" style={{ padding: 8 }}>
                    {selectedRun.status === "running" ? "Waiting for the agent to respond…" : "No events were recorded for this run."}
                  </div>
                )}
                {selectedEvents.map((ev, i) => (
                  <EventRow key={i} event={ev} />
                ))}
              </div>
            </div>
          )}
        </div>
      </div>

      {confirm && (
        <Modal
          title={`Run ${confirm.harness.label}?`}
          onClose={() => !starting && setConfirm(null)}
          footer={
            <>
              <button type="button" className="btn" onClick={() => setConfirm(null)} disabled={starting}>
                Cancel
              </button>
              <button type="button" className="btn primary" onClick={() => void startRun()} disabled={starting}>
                {starting ? <Loader2 size={14} className="spin" /> : <Play size={14} />}
                {starting ? "Starting…" : "Approve & run"}
              </button>
            </>
          }
        >
          <p className="small" style={{ marginTop: 0, color: "var(--text-soft)" }}>
            This launches an external CLI agent on your machine. It can read and modify files inside the workspace
            and run commands according to its own permission settings. Nivora does not add auto-approval flags.
          </p>
          <div className="ai-context-chip" style={{ marginBottom: 8 }}>
            <strong>Harness:</strong> {confirm.harness.label} ({confirm.harness.path})
          </div>
          <div className="ai-context-chip" style={{ marginBottom: 8 }}>
            <strong>Workspace:</strong> {app.activeProject?.path}
          </div>
          {confirm.model && (
            <div className="ai-context-chip" style={{ marginBottom: 8 }}>
              <strong>Model:</strong> {confirm.model}
            </div>
          )}
          <div className="ai-context-chip" style={{ whiteSpace: "pre-wrap", maxHeight: 140, overflow: "auto" }}>
            <strong>Prompt:</strong> {confirm.prompt}
          </div>
        </Modal>
      )}
    </div>
  );
}
