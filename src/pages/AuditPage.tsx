import { useCallback, useEffect, useMemo, useState } from "react";
import { CheckCircle2, Clock, ListChecks, RefreshCw, ScrollText, ShieldCheck, XCircle } from "lucide-react";
import {
  api,
  errorMessage,
  type AppEvent,
  type Approval,
  type AuditEntry,
  type PermissionGrant,
} from "../lib/api";
import { useApp } from "../lib/ctx";
import { relativeTime } from "../lib/format";

type Tab = "audit" | "approvals" | "events" | "permissions";

function approvalTone(status: string): string {
  if (status === "approved") return "green";
  if (status === "denied" || status === "expired") return "red";
  if (status === "pending") return "yellow";
  return "";
}

export function AuditPage() {
  const app = useApp();
  const projectId = app.activeProject?.id ?? "";
  const [tab, setTab] = useState<Tab>("audit");
  const [entries, setEntries] = useState<AuditEntry[]>([]);
  const [approvals, setApprovals] = useState<Approval[]>([]);
  const [events, setEvents] = useState<AppEvent[]>([]);
  const [grants, setGrants] = useState<PermissionGrant[]>([]);
  const [filterAction, setFilterAction] = useState("");
  const [filterWorkspace, setFilterWorkspace] = useState("");
  const [loading, setLoading] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      if (tab === "audit") {
        setEntries(
          await api.auditList({
            action: filterAction.trim() || null,
            workspace: filterWorkspace.trim() || null,
            limit: 300,
          }),
        );
      } else if (tab === "approvals") {
        setApprovals(await api.approvalHistory());
      } else if (tab === "events") {
        setEvents(await api.eventsReplay(projectId || null, null, null, null));
      } else {
        setGrants(await api.listPermissions());
      }
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setLoading(false);
    }
  }, [tab, filterAction, filterWorkspace, projectId, app]);

  useEffect(() => {
    void load();
  }, [load]);

  const actions = useMemo(() => Array.from(new Set(entries.map((e) => e.action))).sort(), [entries]);

  const toggleGrant = async (g: PermissionGrant) => {
    try {
      await api.setPermission(g.scope, g.scope_id, g.permission, !g.granted);
      await load();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1>Audit &amp; Activity</h1>
          <p>Local history of what agents, tools and you did — plus permission grants and replayable events.</p>
        </div>
        <button type="button" className="btn ghost" onClick={() => void load()} disabled={loading}>
          <RefreshCw size={14} className={loading ? "spin" : ""} /> Refresh
        </button>
      </div>

      <div className="tabs" style={{ marginBottom: 14 }}>
        <button type="button" className={`tab ${tab === "audit" ? "active" : ""}`} onClick={() => setTab("audit")}>
          <ScrollText size={13} style={{ verticalAlign: -2, marginRight: 5 }} /> Audit log
        </button>
        <button type="button" className={`tab ${tab === "approvals" ? "active" : ""}`} onClick={() => setTab("approvals")}>
          <CheckCircle2 size={13} style={{ verticalAlign: -2, marginRight: 5 }} /> Approvals
        </button>
        <button type="button" className={`tab ${tab === "events" ? "active" : ""}`} onClick={() => setTab("events")}>
          <Clock size={13} style={{ verticalAlign: -2, marginRight: 5 }} /> Event replay
        </button>
        <button type="button" className={`tab ${tab === "permissions" ? "active" : ""}`} onClick={() => setTab("permissions")}>
          <ShieldCheck size={13} style={{ verticalAlign: -2, marginRight: 5 }} /> Permissions
        </button>
      </div>

      {tab === "audit" && (
        <>
          <div className="row wrap" style={{ marginBottom: 12 }}>
            <input className="input sm" style={{ width: 220 }} placeholder="Filter by action (e.g. agent.finished)" value={filterAction} onChange={(e) => setFilterAction(e.target.value)} list="audit-actions" />
            <datalist id="audit-actions">
              {actions.map((a) => <option key={a} value={a} />)}
            </datalist>
            <input className="input sm" style={{ width: 280 }} placeholder="Filter by workspace path" value={filterWorkspace} onChange={(e) => setFilterWorkspace(e.target.value)} />
            <span className="small muted">{entries.length} entries</span>
          </div>
          {entries.length === 0 && <div className="card small muted">No audit entries match.</div>}
          <div className="table-wrap">
            {entries.length > 0 && (
              <table className="table">
                <thead>
                  <tr>
                    <th>When</th>
                    <th>Actor</th>
                    <th>Action</th>
                    <th>Target</th>
                    <th>Outcome</th>
                    <th>Detail</th>
                  </tr>
                </thead>
                <tbody>
                  {entries.map((e) => (
                    <tr key={e.id}>
                      <td className="small muted" title={new Date(e.ts).toLocaleString()}>{relativeTime(e.ts)}</td>
                      <td className="small">{e.actor}</td>
                      <td className="small mono">{e.action}</td>
                      <td className="small mono" style={{ maxWidth: 200, wordBreak: "break-all" }}>{e.target}</td>
                      <td className="small">{e.outcome}</td>
                      <td className="small muted" style={{ maxWidth: 360, wordBreak: "break-word" }}>{e.detail}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>
        </>
      )}

      {tab === "approvals" && (
        <div className="stack">
          {approvals.length === 0 && <div className="card small muted">No approval requests recorded yet.</div>}
          {approvals.map((a) => (
            <div key={a.id} className="card">
              <div className="row wrap">
                <span className={`badge ${approvalTone(a.status)}`}>{a.status}</span>
                <strong className="grow">{a.explanation || a.action}</strong>
                <span className="small muted">{relativeTime(a.created)}</span>
              </div>
              <div className="small muted mono" style={{ marginTop: 4, wordBreak: "break-word" }}>
                {a.action} {a.executable} {a.args.join(" ")}
              </div>
              {a.target_paths.length > 0 && (
                <div className="small muted" style={{ marginTop: 4 }}>
                  Paths: <span className="mono">{a.target_paths.join(", ")}</span>
                </div>
              )}
              {a.permissions.length > 0 && (
                <div className="row wrap" style={{ gap: 4, marginTop: 6 }}>
                  {a.permissions.map((p) => <span key={p} className="badge">{p}</span>)}
                </div>
              )}
              {(a.decided_by || a.decision_note) && (
                <div className="small muted" style={{ marginTop: 6 }}>
                  Decided by {a.decided_by || "unknown"}{a.decision_note ? ` — ${a.decision_note}` : ""}
                </div>
              )}
            </div>
          ))}
        </div>
      )}

      {tab === "events" && (
        <>
          <div className="small muted" style={{ marginBottom: 10 }}>
            {projectId ? "Replaying events for the active project." : "Showing all projects — select a workspace to narrow this down."}
          </div>
          {events.length === 0 && <div className="card small muted">No events recorded yet.</div>}
          <div className="stack">
            {events.slice().reverse().map((e) => (
              <div key={e.id} className="card" style={{ padding: "8px 12px" }}>
                <div className="row" style={{ gap: 8 }}>
                  <span className="badge">{e.kind}</span>
                  <span className="small muted grow">
                    {new Date(e.ts).toLocaleString()} · seq {e.seq}
                    {e.session_id ? ` · session ${e.session_id.slice(0, 8)}` : ""}
                  </span>
                </div>
                <pre className="tool-result" style={{ marginTop: 6, maxHeight: 160 }}>{JSON.stringify(e.payload, null, 2)}</pre>
              </div>
            ))}
          </div>
        </>
      )}

      {tab === "permissions" && (
        <>
          <div className="small muted" style={{ marginBottom: 10 }}>
            Permission grants scope approvals and MCP tool access. Defaults are deny-until-approved for risky actions.
          </div>
          {grants.length === 0 && (
            <div className="card small muted">
              <ListChecks size={14} style={{ verticalAlign: -2, marginRight: 6 }} />
              No explicit permission grants yet.
            </div>
          )}
          <div className="table-wrap">
            {grants.length > 0 && (
              <table className="table">
                <thead>
                  <tr>
                    <th>Scope</th>
                    <th>Scope id</th>
                    <th>Permission</th>
                    <th>Granted</th>
                  </tr>
                </thead>
                <tbody>
                  {grants.map((g) => (
                    <tr key={`${g.scope}:${g.scope_id}:${g.permission}`}>
                      <td className="small">{g.scope}</td>
                      <td className="small mono">{g.scope_id || "—"}</td>
                      <td className="small mono">{g.permission}</td>
                      <td>
                        <button
                          type="button"
                          className="btn sm"
                          onClick={() => void toggleGrant(g)}
                          title="Toggle grant"
                        >
                          {g.granted ? <CheckCircle2 size={12} style={{ color: "var(--success)" }} /> : <XCircle size={12} style={{ color: "var(--danger)" }} />}
                          {g.granted ? " granted" : " denied"}
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>
        </>
      )}
    </div>
  );
}
