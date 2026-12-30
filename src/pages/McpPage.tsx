import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  KeyRound,
  Loader2,
  Plug,
  Plus,
  RefreshCw,
  Search,
  ScrollText,
  Server,
  Settings2,
  Store,
  Terminal,
  Trash2,
  Wrench,
} from "lucide-react";
import {
  api,
  errorMessage,
  type McpApplyResult,
  type McpAuditEntry,
  type McpCurated,
  type McpServerInfo,
  type McpTool,
} from "../lib/api";
import { useApp } from "../lib/ctx";
import { prettyJson } from "../lib/format";
import { Modal } from "../components/Modal";

type Tab = "marketplace" | "installed" | "custom" | "audit";

function authLabel(auth: string): string {
  if (auth === "required") return "Token required";
  if (auth === "optional") return "Optional token";
  return "No auth";
}

function StatusBadge({ status }: { status: string }) {
  if (status === "connected") return <span className="badge green"><CheckCircle2 size={11} /> connected</span>;
  if (status === "connecting") return <span className="badge cyan"><Loader2 size={11} className="spin" /> connecting</span>;
  if (status === "needs_token") return <span className="badge yellow"><KeyRound size={11} /> token needed</span>;
  if (status.startsWith("error")) {
    return (
      <span className="badge red" title={status}>
        <AlertTriangle size={11} /> error
      </span>
    );
  }
  if (status === "disabled") return <span className="badge">disabled</span>;
  return <span className="badge">{status}</span>;
}

export function McpPage() {
  const app = useApp();
  const [tab, setTab] = useState<Tab>("marketplace");
  const [curated, setCurated] = useState<McpCurated[]>([]);
  const [servers, setServers] = useState<McpServerInfo[]>([]);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [installTarget, setInstallTarget] = useState<McpCurated | null>(null);
  const [installToken, setInstallToken] = useState("");
  const [tokenTarget, setTokenTarget] = useState<McpServerInfo | null>(null);
  const [tokenDraft, setTokenDraft] = useState("");
  const [expandedTool, setExpandedTool] = useState<string | null>(null);
  const [toolArgs, setToolArgs] = useState<Record<string, string>>({});
  const [toolResult, setToolResult] = useState<Record<string, { ok: boolean; text: string }>>({});
  const [callingTool, setCallingTool] = useState<string | null>(null);
  const [custom, setCustom] = useState({ name: "", url: "", description: "", token: "" });
  const [addingCustom, setAddingCustom] = useState(false);
  const [customMode, setCustomMode] = useState<"http" | "stdio">("http");
  const [stdio, setStdio] = useState({ name: "", command: "", args: "", env: "", description: "" });
  const [audit, setAudit] = useState<McpAuditEntry[]>([]);
  const [applying, setApplying] = useState(false);
  const [applyResult, setApplyResult] = useState<McpApplyResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [category, setCategory] = useState("All");
  const [onlyInstalled, setOnlyInstalled] = useState(false);
  const [noAuthOnly, setNoAuthOnly] = useState(false);
  const [sortBy, setSortBy] = useState<"name" | "publisher" | "category">("name");

  const refreshServers = useCallback(async () => {
    try {
      setServers(await api.listMcpServers());
    } catch (e) {
      setError(errorMessage(e));
    }
  }, []);

  const refreshAudit = useCallback(async () => {
    try {
      setAudit(await api.mcpAudit(null, 200));
    } catch (e) {
      setError(errorMessage(e));
    }
  }, []);

  useEffect(() => {
    (async () => {
      try {
        const [list] = await Promise.all([api.mcpCurated(), refreshServers()]);
        setCurated(list);
      } catch (e) {
        setError(errorMessage(e));
      }
    })();
  }, [refreshServers]);

  useEffect(() => {
    if (tab === "audit") void refreshAudit();
  }, [tab, refreshAudit]);

  const installedById = useMemo(() => new Map(servers.map((s) => [s.server.id, s])), [servers]);

  const categories = useMemo(
    () => ["All", ...Array.from(new Set(curated.map((c) => c.category))).sort()],
    [curated],
  );
  const filteredCurated = useMemo(() => {
    const q = query.trim().toLowerCase();
    const list = curated.filter((c) => {
      if (category !== "All" && c.category !== category) return false;
      if (onlyInstalled && !installedById.has(c.id)) return false;
      if (noAuthOnly && c.auth !== "none") return false;
      if (!q) return true;
      return `${c.name} ${c.publisher} ${c.category} ${c.description} ${c.url}`.toLowerCase().includes(q);
    });
    return [...list].sort((a, b) => {
      const key = sortBy === "publisher" ? "publisher" : sortBy === "category" ? "category" : "name";
      return a[key].localeCompare(b[key]) || a.name.localeCompare(b.name);
    });
  }, [curated, query, category, onlyInstalled, noAuthOnly, sortBy, installedById]);

  const upsertServer = (info: McpServerInfo) => {
    setServers((prev) => {
      const idx = prev.findIndex((s) => s.server.id === info.server.id);
      if (idx === -1) return [...prev, info];
      const next = [...prev];
      next[idx] = info;
      return next;
    });
  };

  const openInstall = (c: McpCurated) => {
    setInstallToken("");
    setInstallTarget(c);
  };

  const doInstall = async () => {
    if (!installTarget) return;
    const c = installTarget;
    if (c.auth === "required" && !installToken.trim()) {
      setError("This server requires a token.");
      return;
    }
    setBusyId(c.id);
    setError(null);
    try {
      const info = await api.installMcpServer(c.id, installToken.trim() || null);
      upsertServer(info);
      setInstallTarget(null);
      if (info.server.status === "connected") {
        app.toast(`${c.name} installed — ${info.tools.length} tools available`, "success");
        setTab("installed");
      } else if (info.server.status.startsWith("error")) {
        app.toast(`${c.name}: ${info.server.status}`, "error");
        setTab("installed");
      } else {
        app.toast(`${c.name}: ${info.server.status}`, "info");
        setTab("installed");
      }
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusyId(null);
    }
  };

  const reconnect = async (id: string) => {
    setBusyId(id);
    setError(null);
    try {
      const info = await api.connectMcpServer(id);
      upsertServer(info);
      if (info.server.status === "connected") app.toast(`${info.server.name} connected`, "success");
      else if (info.server.status.startsWith("error")) app.toast(info.server.status, "error");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setBusyId(null);
    }
  };

  const toggleEnabled = async (info: McpServerInfo, enabled: boolean) => {
    setBusyId(info.server.id);
    try {
      const updated = await api.setMcpEnabled(info.server.id, enabled);
      upsertServer(updated);
      if (enabled && updated.server.status.startsWith("error")) app.toast(updated.server.status, "error");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setBusyId(null);
    }
  };

  const removeServer = async (info: McpServerInfo) => {
    try {
      await api.removeMcpServer(info.server.id);
      setServers((prev) => prev.filter((s) => s.server.id !== info.server.id));
      app.toast(`Removed ${info.server.name}`, "info");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const saveToken = async () => {
    if (!tokenTarget) return;
    setBusyId(tokenTarget.server.id);
    try {
      const updated = await api.setMcpToken(tokenTarget.server.id, tokenDraft.trim());
      upsertServer(updated);
      setTokenTarget(null);
      if (updated.server.status === "connected") app.toast(`${updated.server.name} connected`, "success");
      else if (updated.server.status.startsWith("error")) app.toast(updated.server.status, "error");
      else app.toast("Token updated", "success");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setBusyId(null);
    }
  };

  const addCustom = async () => {
    if (!custom.name.trim() || !custom.url.trim()) {
      setError("Name and URL are required.");
      return;
    }
    setAddingCustom(true);
    setError(null);
    try {
      const info = await api.addCustomMcp({
        name: custom.name.trim(),
        url: custom.url.trim(),
        description: custom.description.trim() || null,
        token: custom.token.trim() || null,
      });
      upsertServer(info);
      setCustom({ name: "", url: "", description: "", token: "" });
      if (info.server.status === "connected") app.toast(`${info.server.name} connected — ${info.tools.length} tools`, "success");
      else if (info.server.status.startsWith("error")) app.toast(info.server.status, "error");
      setTab("installed");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setAddingCustom(false);
    }
  };

  const addStdio = async () => {
    if (!stdio.name.trim() || !stdio.command.trim()) {
      setError("Name and command are required.");
      return;
    }
    setAddingCustom(true);
    setError(null);
    try {
      const args = stdio.args.trim() ? stdio.args.trim().split(/\s+/) : [];
      const env: Record<string, string> = {};
      for (const line of stdio.env.split("\n")) {
        const idx = line.indexOf("=");
        if (idx > 0) env[line.slice(0, idx).trim()] = line.slice(idx + 1).trim();
      }
      const info = await api.addStdioMcp({
        name: stdio.name.trim(),
        command: stdio.command.trim(),
        args,
        env,
        description: stdio.description.trim() || undefined,
      });
      upsertServer(info);
      setStdio({ name: "", command: "", args: "", env: "", description: "" });
      if (info.server.status === "connected") app.toast(`${info.server.name} connected — ${info.tools.length} tools`, "success");
      else if (info.server.status.startsWith("error")) app.toast(info.server.status, "error");
      setTab("installed");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setAddingCustom(false);
    }
  };

  const toggleToolPermission = async (serverId: string, tool: McpTool) => {
    try {
      const next = !tool.allowed;
      await api.setMcpToolPermission(serverId, tool.name, "application", null, next, false);
      app.toast(`${tool.name} ${next ? "allowed" : "disabled"}`, "info");
      await refreshServers();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const callTool = async (serverId: string, tool: McpTool) => {
    const key = `${serverId}:${tool.name}`;
    const raw = toolArgs[key] ?? "{}";
    setCallingTool(key);
    try {
      const result = await api.callMcpTool(serverId, tool.name, raw);
      setToolResult((prev) => ({ ...prev, [key]: { ok: true, text: result } }));
    } catch (e) {
      const msg = errorMessage(e);
      setToolResult((prev) => ({
        ...prev,
        [key]: {
          ok: false,
          text: msg.startsWith("APPROVAL_REQUIRED:")
            ? "This tool needs your approval first. Approve it in the approval dialog, then call the tool again."
            : msg,
        },
      }));
    } finally {
      setCallingTool(null);
    }
  };

  const applyToOpencode = async () => {
    setApplying(true);
    setApplyResult(null);
    try {
      const result = await api.applyMcpToOpencode();
      setApplyResult(result);
      app.toast(`OpenCode config updated (${result.servers.length} servers)`, "success");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setApplying(false);
    }
  };

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1>MCP marketplace</h1>
          <p>
            One-tap remote MCP servers over Streamable HTTP, plus custom HTTP or local STDIO servers you configure
            yourself. Tokens and STDIO env values are stored in the system keyring, never in the database.
          </p>
        </div>
        <div className="tabs">
          <button type="button" className={`tab ${tab === "marketplace" ? "active" : ""}`} onClick={() => setTab("marketplace")}>
            <Store size={13} style={{ verticalAlign: -2, marginRight: 5 }} />
            Marketplace
          </button>
          <button type="button" className={`tab ${tab === "installed" ? "active" : ""}`} onClick={() => setTab("installed")}>
            <Plug size={13} style={{ verticalAlign: -2, marginRight: 5 }} />
            Installed ({servers.length})
          </button>
          <button type="button" className={`tab ${tab === "custom" ? "active" : ""}`} onClick={() => setTab("custom")}>
            <Plus size={13} style={{ verticalAlign: -2, marginRight: 5 }} />
            Custom
          </button>
          <button type="button" className={`tab ${tab === "audit" ? "active" : ""}`} onClick={() => setTab("audit")}>
            <ScrollText size={13} style={{ verticalAlign: -2, marginRight: 5 }} />
            Audit
          </button>
        </div>
      </div>

      {error && (
        <div className="banner error" style={{ marginBottom: 14 }}>
          <AlertTriangle size={14} />
          <span className="grow">{error}</span>
          <button type="button" className="btn ghost sm" onClick={() => setError(null)}>Dismiss</button>
        </div>
      )}

      {tab === "marketplace" && (
        <div className="mcp-marketplace">
          <div className="mcp-controls">
            <div className="mcp-search">
              <Search size={14} />
              <input
                className="input"
                aria-label="Search MCP servers"
                placeholder="Search MCP servers, publishers, categories…"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
              />
            </div>
            <div className="mcp-toggles">
              <button
                type="button"
                className={`chip ${onlyInstalled ? "active" : ""}`}
                onClick={() => setOnlyInstalled((v) => !v)}
                title="Show only installed servers"
              >
                <Plug size={11} /> Installed
              </button>
              <button
                type="button"
                className={`chip ${noAuthOnly ? "active" : ""}`}
                onClick={() => setNoAuthOnly((v) => !v)}
                title="Show servers that need no token"
              >
                <KeyRound size={11} /> No auth
              </button>
            </div>
            <select
              className="input sm mcp-sort"
              aria-label="Sort servers"
              value={sortBy}
              onChange={(e) => setSortBy(e.target.value as "name" | "publisher" | "category")}
            >
              <option value="name">Sort: Name</option>
              <option value="publisher">Sort: Publisher</option>
              <option value="category">Sort: Category</option>
            </select>
            <span className="small muted">
              {filteredCurated.length} of {curated.length} servers
            </span>
          </div>
          <div className="mcp-categories">
            {categories.map((cat) => (
              <button
                key={cat}
                type="button"
                className={`chip ${category === cat ? "active" : ""}`}
                onClick={() => setCategory(cat)}
              >
                {cat}
              </button>
            ))}
          </div>
          {filteredCurated.length === 0 && (
            <div className="card empty-state" style={{ padding: 32 }}>
              <Search size={26} style={{ color: "var(--accent)" }} />
              <h3>No servers match</h3>
              <p>Try another name, publisher or category.</p>
              <button
                type="button"
                className="btn sm"
                onClick={() => {
                  setQuery("");
                  setCategory("All");
                  setOnlyInstalled(false);
                  setNoAuthOnly(false);
                  setSortBy("name");
                }}
              >
                Clear filters
              </button>
            </div>
          )}
          <div className="catalog-list">
          {filteredCurated.map((c) => {
            const installed = installedById.get(c.id);
            const busy = busyId === c.id;
            return (
              <div className="catalog-row" key={c.id}>
                <div className="catalog-main">
                  <div className="row wrap" style={{ gap: 8 }}>
                    <h3>{c.name}</h3>
                    <span className="badge purple">{c.category}</span>
                    {installed && (
                      <span className={`badge ${installed.server.status === "connected" ? "green" : installed.server.status.startsWith("error") ? "red" : "yellow"}`}>
                        {installed.server.status === "connected" ? "Installed" : installed.server.status.startsWith("error") ? "Installed · error" : "Installed"}
                      </span>
                    )}
                  </div>
                  <p className="catalog-desc">{c.description}</p>
                  <div className="catalog-meta">
                    <span className="small muted">{c.publisher}</span>
                    <span className={`badge ${c.auth === "required" ? "yellow" : c.auth === "optional" ? "cyan" : "green"}`}>
                      {authLabel(c.auth)}
                    </span>
                    <span className="small muted mono truncate" style={{ maxWidth: 360 }} title={c.url}>{c.url}</span>
                  </div>
                </div>
                <div className="catalog-actions">
                  {installed ? (
                    <>
                      <button type="button" className="btn sm" onClick={() => setTab("installed")}>
                        Manage
                      </button>
                      <button
                        type="button"
                        className="btn sm"
                        disabled={busy}
                        onClick={() => void reconnect(c.id)}
                      >
                        <RefreshCw size={12} className={busy ? "spin" : ""} /> Reconnect
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      className="btn primary sm"
                      disabled={busy}
                      onClick={() => openInstall(c)}
                    >
                      {busy ? <Loader2 size={13} className="spin" /> : <Plus size={13} />}
                      {busy ? "Installing…" : "Install"}
                    </button>
                  )}
                </div>
              </div>
            );
          })}
          </div>
        </div>
      )}

      {tab === "installed" && (
        <div className="mcp-installed">
          <div className="row wrap">
            <button type="button" className="btn" onClick={() => void applyToOpencode()} disabled={applying}>
              {applying ? <Loader2 size={14} className="spin" /> : <Settings2 size={14} />}
              Apply enabled servers to OpenCode config
            </button>
            <button type="button" className="btn ghost" onClick={() => void refreshServers()}>
              <RefreshCw size={14} /> Refresh
            </button>
            <span className="small muted">
              Writes <span className="mono">~/.config/opencode/opencode.json</span> (with a backup) so OpenCode agents can use the same servers.
            </span>
          </div>
          {applyResult && (
            <div className="banner success">
              <CheckCircle2 size={14} />
              <span className="grow">
                Updated <span className="mono">{applyResult.path}</span> with {applyResult.servers.length} server
                {applyResult.servers.length === 1 ? "" : "s"}
                {applyResult.backup ? ` · backup: ${applyResult.backup}` : ""}
              </span>
            </div>
          )}
          {servers.length === 0 && (
            <div className="card empty-state" style={{ padding: 36 }}>
              <Server size={30} style={{ color: "var(--accent)" }} />
              <h3>No MCP servers installed</h3>
              <p>Install one from the Marketplace tab, or add your own Streamable HTTP endpoint in Custom.</p>
              <button type="button" className="btn primary sm" onClick={() => setTab("marketplace")}>
                Browse marketplace
              </button>
            </div>
          )}
          {servers.map((info) => {
            const s = info.server;
            const busy = busyId === s.id;
            return (
              <div className="mcp-server" key={s.id}>
                <div className="mcp-server-head">
                  <Server size={16} style={{ color: "var(--accent-2)" }} />
                  <div style={{ minWidth: 0 }}>
                    <div className="row" style={{ gap: 8 }}>
                      <strong>{s.name}</strong>
                      <span className="badge">{s.publisher}</span>
                      {info.has_token && <span className="badge cyan"><KeyRound size={10} /> token stored</span>}
                    </div>
                    <div className="small muted mono truncate" style={{ maxWidth: 520 }} title={s.url}>{s.url}</div>
                  </div>
                  <span className="grow" />
                  <StatusBadge status={s.status} />
                  <button
                    type="button"
                    className={`switch ${s.enabled ? "on" : ""}`}
                    disabled={busy}
                    onClick={() => void toggleEnabled(info, !s.enabled)}
                    title={s.enabled ? "Disable server" : "Enable & connect"}
                    aria-label="Toggle server"
                  />
                  <button type="button" className="btn sm" disabled={busy} onClick={() => void reconnect(s.id)}>
                    <RefreshCw size={12} className={busy ? "spin" : ""} /> Reconnect
                  </button>
                  <button
                    type="button"
                    className="btn sm"
                    onClick={() => {
                      setTokenTarget(info);
                      setTokenDraft("");
                    }}
                  >
                    <KeyRound size={12} /> Token
                  </button>
                  <button type="button" className="btn ghost icon sm" title="Remove server" onClick={() => void removeServer(info)}>
                    <Trash2 size={14} />
                  </button>
                </div>
                {s.status.startsWith("error") && (
                  <div className="mcp-server-body" style={{ paddingTop: 0 }}>
                    <div className="banner error small">
                      <AlertTriangle size={13} />
                      <span className="grow">{s.status.replace(/^error:\s*/, "")}</span>
                    </div>
                  </div>
                )}
                <div className="mcp-server-body">
                  {s.description && <div className="small muted">{s.description}</div>}
                  {info.tools.length === 0 ? (
                    <div className="small muted">
                      {s.status === "connected" ? "This server exposes no tools." : "Connect the server to list its tools."}
                    </div>
                  ) : (
                    info.tools.map((tool) => {
                      const key = `${s.id}:${tool.name}`;
                      const open = expandedTool === key;
                      const result = toolResult[key];
                      return (
                        <div className="tool-row" key={tool.name}>
                          <div
                            className="tool-row-head"
                            onClick={() => setExpandedTool(open ? null : key)}
                          >
                            {open ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
                            <Wrench size={13} style={{ color: "var(--accent-2)" }} />
                            <span className="mono" style={{ fontWeight: 600, fontSize: 12.5 }}>{tool.name}</span>
                            {tool.read_only && <span className="badge green">read-only</span>}
                            <span className="small muted truncate grow">{tool.description}</span>
                            <button
                              type="button"
                              className={`badge ${tool.allowed ? "green" : "red"}`}
                              title={tool.allowed ? "Tool allowed — click to disable" : "Tool disabled — click to allow"}
                              onClick={(e) => {
                                e.stopPropagation();
                                void toggleToolPermission(s.id, tool);
                              }}
                            >
                              {tool.allowed ? "allowed" : "disabled"}
                            </button>
                          </div>
                          {open && (
                            <div className="tool-row-body">
                              {tool.description && <div className="small" style={{ color: "var(--text-soft)" }}>{tool.description}</div>}
                              <div className="small muted">Input schema</div>
                              <pre className="tool-schema">{prettyJson(tool.schema)}</pre>
                              <div className="small muted">Arguments (JSON object)</div>
                              <textarea
                                className="textarea mono"
                                style={{ minHeight: 64, fontSize: 12 }}
                                value={toolArgs[key] ?? "{}"}
                                onChange={(e) => setToolArgs((prev) => ({ ...prev, [key]: e.target.value }))}
                                spellCheck={false}
                              />
                              <div className="row">
                                <button
                                  type="button"
                                  className="btn primary sm"
                                  disabled={callingTool === key || s.status !== "connected"}
                                  onClick={() => void callTool(s.id, tool)}
                                >
                                  {callingTool === key ? <Loader2 size={12} className="spin" /> : <Wrench size={12} />}
                                  {callingTool === key ? "Calling…" : "Call tool"}
                                </button>
                                <span className="small muted">Calls go directly from Kelmis to the server.</span>
                              </div>
                              {result && (
                                <>
                                  <div className="small muted">Result</div>
                                  <pre className="tool-result" style={result.ok ? undefined : { color: "#fca5a5" }}>{result.text}</pre>
                                </>
                              )}
                            </div>
                          )}
                        </div>
                      );
                    })
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}

      {tab === "custom" && (
        <div className="card" style={{ maxWidth: 660, display: "flex", flexDirection: "column", gap: 12 }}>
          <div>
            <div style={{ fontWeight: 700, fontSize: 15 }}>Add a custom MCP server</div>
            <div className="small muted">
              Remote Streamable HTTP endpoints or a local STDIO command. HTTPS is required for remote hosts except localhost.
              {customMode === "stdio" && " STDIO commands are spawned directly (never through a shell) only when you connect or call a tool."}
            </div>
          </div>
          <div className="tabs">
            <button type="button" className={`tab ${customMode === "http" ? "active" : ""}`} onClick={() => setCustomMode("http")}>Remote HTTP</button>
            <button type="button" className={`tab ${customMode === "stdio" ? "active" : ""}`} onClick={() => setCustomMode("stdio")}>
              <Terminal size={12} style={{ verticalAlign: -2, marginRight: 4 }} /> Local STDIO
            </button>
          </div>
          {customMode === "http" ? (
            <>
              <div className="field">
                <label>Name</label>
                <input className="input" placeholder="My internal tools" value={custom.name} onChange={(e) => setCustom({ ...custom, name: e.target.value })} />
              </div>
              <div className="field">
                <label>Server URL</label>
                <input className="input mono" placeholder="https://mcp.example.com/mcp" value={custom.url} onChange={(e) => setCustom({ ...custom, url: e.target.value })} />
              </div>
              <div className="field">
                <label>Description (optional)</label>
                <input className="input" placeholder="What does this server provide?" value={custom.description} onChange={(e) => setCustom({ ...custom, description: e.target.value })} />
              </div>
              <div className="field">
                <label>Bearer token (optional, stored in the system keyring)</label>
                <input className="input" type="password" placeholder="Leave empty if the server needs no auth" value={custom.token} onChange={(e) => setCustom({ ...custom, token: e.target.value })} />
              </div>
              <div className="row">
                <button type="button" className="btn primary" onClick={() => void addCustom()} disabled={addingCustom || !custom.name.trim() || !custom.url.trim()}>
                  {addingCustom ? <Loader2 size={14} className="spin" /> : <Plus size={14} />}
                  {addingCustom ? "Connecting…" : "Add & connect"}
                </button>
              </div>
            </>
          ) : (
            <>
              <div className="field">
                <label>Name</label>
                <input className="input" placeholder="Filesystem tools" value={stdio.name} onChange={(e) => setStdio({ ...stdio, name: e.target.value })} />
              </div>
              <div className="row wrap">
                <div className="field" style={{ flex: 1, minWidth: 160 }}>
                  <label>Command</label>
                  <input className="input mono" placeholder="npx" value={stdio.command} onChange={(e) => setStdio({ ...stdio, command: e.target.value })} />
                </div>
                <div className="field" style={{ flex: 2, minWidth: 220 }}>
                  <label>Arguments (space separated)</label>
                  <input className="input mono" placeholder="-y @modelcontextprotocol/server-filesystem /path" value={stdio.args} onChange={(e) => setStdio({ ...stdio, args: e.target.value })} />
                </div>
              </div>
              <div className="field">
                <label>Environment variables (KEY=value, one per line — values stored in the system keyring)</label>
                <textarea className="textarea mono" rows={3} placeholder="API_TOKEN=..." value={stdio.env} onChange={(e) => setStdio({ ...stdio, env: e.target.value })} spellCheck={false} />
              </div>
              <div className="field">
                <label>Description (optional)</label>
                <input className="input" placeholder="What does this server provide?" value={stdio.description} onChange={(e) => setStdio({ ...stdio, description: e.target.value })} />
              </div>
              <div className="row">
                <button type="button" className="btn primary" onClick={() => void addStdio()} disabled={addingCustom || !stdio.name.trim() || !stdio.command.trim()}>
                  {addingCustom ? <Loader2 size={14} className="spin" /> : <Plus size={14} />}
                  {addingCustom ? "Starting…" : "Add & connect"}
                </button>
              </div>
            </>
          )}
        </div>
      )}

      {tab === "audit" && (
        <div className="stack">
          <div className="row">
            <span className="small muted grow">Every MCP tool call, denial and approval request is logged locally.</span>
            <button type="button" className="btn sm ghost" onClick={() => void refreshAudit()}>
              <RefreshCw size={12} /> Refresh
            </button>
          </div>
          {audit.length === 0 && <div className="card small muted">No MCP activity recorded yet.</div>}
          {audit.length > 0 && (
            <div className="table-wrap">
              <table className="table">
                <thead>
                  <tr>
                    <th>When</th>
                    <th>Server</th>
                    <th>Tool</th>
                    <th>Action</th>
                    <th>Outcome</th>
                    <th>Duration</th>
                    <th>Detail</th>
                  </tr>
                </thead>
                <tbody>
                  {audit.map((a) => (
                    <tr key={a.id}>
                      <td className="small muted">{new Date(a.ts).toLocaleTimeString()}</td>
                      <td className="small mono">{a.server_id}</td>
                      <td className="small mono">{a.tool_name}</td>
                      <td className="small">{a.action}</td>
                      <td>
                        <span className={`badge ${a.outcome === "ok" ? "green" : a.outcome === "denied" ? "red" : a.outcome === "pending_approval" ? "yellow" : ""}`}>{a.outcome}</span>
                      </td>
                      <td className="small muted">{a.duration_ms} ms</td>
                      <td className="small muted" style={{ maxWidth: 280, wordBreak: "break-word" }}>{a.detail}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      )}

      {installTarget && (
        <Modal
          title={`Install ${installTarget.name}`}
          onClose={() => busyId === null && setInstallTarget(null)}
          footer={
            <>
              <button type="button" className="btn" onClick={() => setInstallTarget(null)} disabled={busyId !== null}>
                Cancel
              </button>
              <button
                type="button"
                className="btn primary"
                onClick={() => void doInstall()}
                disabled={busyId !== null || (installTarget.auth === "required" && !installToken.trim())}
              >
                {busyId ? <Loader2 size={14} className="spin" /> : <Plug size={14} />}
                {busyId ? "Installing…" : "Install & connect"}
              </button>
            </>
          }
        >
          <p className="small" style={{ marginTop: 0, color: "var(--text-soft)" }}>{installTarget.description}</p>
          <div className="ai-context-chip" style={{ marginBottom: 10 }}>
            <span className="mono">{installTarget.url}</span>
          </div>
          {installTarget.auth === "none" ? (
            <div className="banner info small">This server needs no credentials.</div>
          ) : (
            <div className="field">
              <label>
                {installTarget.auth === "required" ? "Access token (required)" : "Access token (optional)"} — stored in the system keyring
              </label>
              <input
                className="input"
                type="password"
                placeholder={installTarget.token_hint || "Token"}
                value={installToken}
                onChange={(e) => setInstallToken(e.target.value)}
                autoFocus
              />
            </div>
          )}
        </Modal>
      )}

      {tokenTarget && (
        <Modal
          title={`Token for ${tokenTarget.server.name}`}
          onClose={() => setTokenTarget(null)}
          footer={
            <>
              <button type="button" className="btn" onClick={() => setTokenTarget(null)}>Cancel</button>
              <button type="button" className="btn primary" onClick={() => void saveToken()} disabled={busyId !== null}>
                {busyId !== null ? <Loader2 size={14} className="spin" /> : <KeyRound size={14} />}
                Save & reconnect
              </button>
            </>
          }
        >
          <p className="small" style={{ marginTop: 0, color: "var(--text-soft)" }}>
            {tokenTarget.has_token
              ? "A token is already stored. Enter a new token to replace it, or save an empty field to remove it."
              : "Enter a bearer token for this server. It is stored in the Linux Secret Service keyring."}
          </p>
          <input
            className="input"
            type="password"
            placeholder={tokenTarget.has_token ? "New token (or leave empty to remove)" : "Token"}
            value={tokenDraft}
            onChange={(e) => setTokenDraft(e.target.value)}
            autoFocus
          />
        </Modal>
      )}
    </div>
  );
}
