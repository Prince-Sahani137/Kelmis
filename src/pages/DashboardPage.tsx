import { useCallback, useEffect, useState } from "react";
import {
  Activity,
  AlertTriangle,
  BarChart3,
  Database,
  Gauge,
  HardDrive,
  Loader2,
  RefreshCw,
  Trash2,
} from "lucide-react";
import { api, errorMessage, type TelemetrySummary } from "../lib/api";
import { useApp } from "../lib/ctx";
import { formatBytes, relativeTime } from "../lib/format";

function Stat({ label, value, hint }: { label: string; value: string; hint?: string }) {
  return (
    <div className="card stat-card">
      <div className="small muted">{label}</div>
      <div className="stat-value">{value}</div>
      {hint && <div className="small muted">{hint}</div>}
    </div>
  );
}

export function DashboardPage() {
  const app = useApp();
  const [summary, setSummary] = useState<TelemetrySummary | null>(null);
  const [loading, setLoading] = useState(false);
  const [pruning, setPruning] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setSummary(await api.telemetrySummary());
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setLoading(false);
    }
  }, [app]);

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), 8000);
    return () => window.clearInterval(timer);
  }, [load]);

  const prune = async () => {
    const ok = await app.confirm({
      title: "Prune metrics",
      message: "Delete the oldest recorded metrics, keeping the latest 5000?",
      confirmLabel: "Prune",
      danger: true,
    });
    if (!ok) return;
    setPruning(true);
    try {
      const n = await api.telemetryPrune(5000);
      app.toast(`Pruned ${n} metric rows`, "info");
      await load();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setPruning(false);
    }
  };

  if (!summary) {
    return (
      <div className="page">
        <div className="empty-state">
          {loading ? <Loader2 size={26} className="spin" /> : <BarChart3 size={30} />}
          <h3>{loading ? "Measuring…" : "Telemetry unavailable"}</h3>
          <button type="button" className="btn primary" onClick={() => void load()}>Refresh</button>
        </div>
      </div>
    );
  }

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1>Telemetry &amp; Headroom</h1>
          <p>Local, measured usage. Nothing is estimated or sent anywhere. Metrics the app cannot observe are shown as unavailable.</p>
        </div>
        <div className="row">
          <button type="button" className="btn ghost" onClick={() => void load()} disabled={loading}>
            <RefreshCw size={14} className={loading ? "spin" : ""} /> Refresh
          </button>
          <button type="button" className="btn ghost" onClick={() => void prune()} disabled={pruning}>
            {pruning ? <Loader2 size={14} className="spin" /> : <Trash2 size={14} />} Prune metrics
          </button>
        </div>
      </div>

      <div className="stat-grid">
        <Stat label="Database size" value={formatBytes(summary.db_bytes)} hint="SQLite file on disk" />
        <Stat label="App memory (RSS)" value={summary.process_rss_bytes > 0 ? formatBytes(summary.process_rss_bytes) : "Unavailable"} hint="Read from /proc/self" />
        <Stat label="Conversations" value={String(summary.conversations)} hint={`${summary.messages} messages`} />
        <Stat label="Agent sessions" value={`${summary.sessions_active} active`} hint={`${summary.sessions_total} total recorded`} />
        <Stat label="Events" value={String(summary.events_total)} hint={`${summary.tool_calls} tool calls · ${summary.shell_commands} command events`} />
        <Stat label="Session output" value={`${summary.output_chars.toLocaleString()} chars`} hint="Captured stdout/stderr text" />
        <Stat label="Verification runs" value={String(summary.verification_runs)} hint={`${summary.verification_failed_checks} failed checks`} />
        <Stat label="Snapshots & worktrees" value={`${summary.checkpoints} / ${summary.worktrees}`} hint="Checkpoints / active worktrees" />
        <Stat label="MCP tool calls" value={String(summary.mcp_calls)} hint="From the MCP audit log" />
        <Stat
          label="Token usage"
          value={summary.token_usage !== null ? summary.token_usage.toLocaleString() : "Unavailable"}
          hint={summary.token_usage_note}
        />
        <Stat
          label="Context window usage"
          value={summary.context_usage !== null ? `${summary.context_usage}%` : "Unavailable"}
          hint={summary.context_usage_note}
        />
      </div>

      <div className="two-col" style={{ marginTop: 18 }}>
        <div className="card">
          <div className="section-title" style={{ marginBottom: 8 }}><Activity size={13} /> Sessions by runtime</div>
          {summary.sessions_by_runtime.length === 0 && <div className="small muted">No sessions recorded yet.</div>}
          {summary.sessions_by_runtime.map((r) => (
            <div key={r.label} className="bar-row">
              <span className="mono small">{r.label || "unknown"}</span>
              <div className="bar-track">
                <div
                  className="bar-fill"
                  style={{ width: `${Math.round((r.count / Math.max(1, summary.sessions_total)) * 100)}%` }}
                />
              </div>
              <span className="small muted">{r.count}</span>
            </div>
          ))}
        </div>
        <div className="card">
          <div className="section-title" style={{ marginBottom: 8 }}><Gauge size={13} /> Sessions by state</div>
          {summary.sessions_by_state.length === 0 && <div className="small muted">No sessions recorded yet.</div>}
          {summary.sessions_by_state.map((r) => (
            <div key={r.label} className="bar-row">
              <span className="mono small">{r.label || "unknown"}</span>
              <div className="bar-track">
                <div
                  className="bar-fill"
                  style={{ width: `${Math.round((r.count / Math.max(1, summary.sessions_total)) * 100)}%` }}
                />
              </div>
              <span className="small muted">{r.count}</span>
            </div>
          ))}
        </div>
      </div>

      <div className="row" style={{ margin: "22px 0 8px", justifyContent: "space-between" }}>
        <div className="section-title"><Database size={13} /> Recorded metrics</div>
        <span className="small muted">Updated {relativeTime(summary.generated_at)}</span>
      </div>
      {summary.recent_metrics.length === 0 ? (
        <div className="card small muted">
          No metrics recorded yet. Metrics appear as you chat, start sessions, run verification checks and call MCP tools.
        </div>
      ) : (
        <div className="table-wrap">
          <table className="table">
            <thead>
              <tr>
                <th>When</th>
                <th>Name</th>
                <th>Value</th>
                <th>Unit</th>
                <th>Source</th>
                <th>Kind</th>
                <th>Runtime</th>
                <th>Session</th>
              </tr>
            </thead>
            <tbody>
              {summary.recent_metrics.map((m) => (
                <tr key={m.id}>
                  <td className="small muted">{relativeTime(m.ts)}</td>
                  <td className="mono small">{m.name}</td>
                  <td className="mono small">{m.value.toLocaleString()}</td>
                  <td className="small muted">{m.unit || "—"}</td>
                  <td className="small muted">{m.source || "—"}</td>
                  <td className="small muted">{m.kind || "—"}</td>
                  <td className="small muted">{m.runtime || "—"}</td>
                  <td className="small mono muted">{m.session_id ? m.session_id.slice(0, 8) : "—"}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <div className="small muted" style={{ marginTop: 12 }}>
        <HardDrive size={12} style={{ verticalAlign: -2 }} /> Headroom note: memory, database and output counters are measured live. Token and context-window headroom stay
        “Unavailable” until a provider or runtime actually reports them.
      </div>
      {summary.token_usage === null && (
        <div className="banner info small" style={{ marginTop: 10 }}>
          <AlertTriangle size={13} /> Token metrics are not estimated from text length — they will appear only when a provider returns real usage numbers.
        </div>
      )}
    </div>
  );
}
