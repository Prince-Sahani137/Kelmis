import { useCallback, useEffect, useState } from "react";
import { AlertTriangle, CheckCircle2, Loader2, RefreshCw, Stethoscope, Wrench, XCircle } from "lucide-react";
import { api, errorMessage, type DiagnosticsReport } from "../lib/api";
import { useApp } from "../lib/ctx";

function statusIcon(status: string) {
  if (status === "ok") return <CheckCircle2 size={15} style={{ color: "var(--success)" }} />;
  if (status === "warn") return <AlertTriangle size={15} style={{ color: "var(--warn)" }} />;
  return <XCircle size={15} style={{ color: "var(--danger)" }} />;
}

export function DiagnosticsPage() {
  const app = useApp();
  const [report, setReport] = useState<DiagnosticsReport | null>(null);
  const [loading, setLoading] = useState(false);

  const run = useCallback(async () => {
    setLoading(true);
    try {
      setReport(await api.runDiagnostics());
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setLoading(false);
    }
  }, [app]);

  useEffect(() => {
    void run();
  }, [run]);

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1>Diagnostics</h1>
          <p>Live checks of this machine: runtimes, Git, shell, keyring, storage, music backend and workspace health.</p>
        </div>
        <button type="button" className="btn primary" onClick={() => void run()} disabled={loading}>
          {loading ? <Loader2 size={14} className="spin" /> : <RefreshCw size={14} />} Run checks
        </button>
      </div>

      {!report ? (
        <div className="card small muted">{loading ? "Probing environment…" : "No report yet."}</div>
      ) : (
        <>
          <div className="row wrap" style={{ marginBottom: 14 }}>
            <span className="badge green"><CheckCircle2 size={11} /> {report.ok} ok</span>
            <span className="badge yellow"><AlertTriangle size={11} /> {report.warnings} warnings</span>
            <span className="badge red"><XCircle size={11} /> {report.failures} failed</span>
            <span className="small muted">{report.os}</span>
          </div>
          <div className="stack">
            {report.checks.map((c) => (
              <div key={c.id} className="card diag-row">
                <div className="row" style={{ gap: 10 }}>
                  <Stethoscope size={14} style={{ color: "var(--muted)" }} />
                  {statusIcon(c.status)}
                  <div className="grow min0">
                    <div style={{ fontWeight: 600 }}>{c.label}</div>
                    <div className="small muted" style={{ wordBreak: "break-word" }}>{c.detail}</div>
                    {c.fix && c.status !== "ok" && (
                      <div className="small" style={{ color: "var(--warn)", marginTop: 4 }}>
                        <Wrench size={11} style={{ verticalAlign: -1 }} /> {c.fix}
                      </div>
                    )}
                  </div>
                  <span className={`badge ${c.status === "ok" ? "green" : c.status === "warn" ? "yellow" : "red"}`}>{c.status}</span>
                </div>
              </div>
            ))}
          </div>
        </>
      )}
    </div>
  );
}
