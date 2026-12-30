import { useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  KeyRound,
  Loader2,
  Plus,
  RefreshCw,
  Save,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import { api, errorMessage, type ProviderInfo } from "../lib/api";
import { useApp } from "../lib/ctx";

function kindLabel(kind: string): string {
  if (kind === "openai") return "OpenAI-compatible";
  if (kind === "anthropic") return "Anthropic";
  if (kind === "gemini") return "Google Gemini";
  return kind;
}

interface ProviderCardProps {
  provider: ProviderInfo;
  isDefault: boolean;
  defaultModel: string;
  onUpdated: (p: ProviderInfo) => void;
  onDeleted: (id: string) => void;
}

function ProviderCard({ provider, isDefault, defaultModel, onUpdated, onDeleted }: ProviderCardProps) {
  const app = useApp();
  const [name, setName] = useState(provider.name);
  const [baseUrl, setBaseUrl] = useState(provider.base_url);
  const [kind, setKind] = useState(provider.kind);
  const [saving, setSaving] = useState(false);
  const [keyInput, setKeyInput] = useState("");
  const [keyBusy, setKeyBusy] = useState(false);
  const [fetching, setFetching] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setName(provider.name);
    setBaseUrl(provider.base_url);
    setKind(provider.kind);
  }, [provider.name, provider.base_url, provider.kind]);

  const dirty = name !== provider.name || baseUrl !== provider.base_url || kind !== provider.kind;

  const save = async () => {
    setSaving(true);
    setError(null);
    try {
      const saved = await api.saveProvider({
        id: provider.id,
        name: name.trim(),
        kind,
        base_url: baseUrl.trim(),
        enabled: provider.enabled,
      });
      onUpdated(saved);
      app.toast(`${saved.name} saved`, "success");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setSaving(false);
    }
  };

  const toggleEnabled = async () => {
    setError(null);
    try {
      const saved = await api.saveProvider({
        id: provider.id,
        name: provider.name,
        kind: provider.kind,
        base_url: provider.base_url,
        enabled: !provider.enabled,
      });
      onUpdated(saved);
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  const saveKey = async () => {
    if (!keyInput.trim()) return;
    setKeyBusy(true);
    setError(null);
    try {
      const updated = await api.setApiKey(provider.id, keyInput.trim());
      onUpdated(updated);
      setKeyInput("");
      app.toast(`API key stored in the system keyring for ${provider.name}`, "success");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setKeyBusy(false);
    }
  };

  const removeKey = async () => {
    setKeyBusy(true);
    setError(null);
    try {
      const updated = await api.deleteApiKey(provider.id);
      onUpdated(updated);
      app.toast("API key removed", "info");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setKeyBusy(false);
    }
  };

  const fetchModels = async () => {
    setFetching(true);
    setError(null);
    try {
      const updated = await api.fetchModels(provider.id);
      onUpdated(updated);
      app.toast(`Fetched ${updated.models.length} models from ${updated.name}`, "success");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setFetching(false);
    }
  };

  const remove = async () => {
    try {
      await api.deleteProvider(provider.id);
      onDeleted(provider.id);
      app.toast(`${provider.name} deleted`, "info");
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  return (
    <div className={`provider-card ${provider.enabled ? "" : "disabled"}`}>
      <div className="pc-head">
        <span className="pc-name grow truncate">{provider.name}</span>
        <span className="badge">{kindLabel(provider.kind)}</span>
        {provider.builtin ? <span className="badge">built-in</span> : <span className="badge purple">custom</span>}
        <button
          type="button"
          className={`switch ${provider.enabled ? "on" : ""}`}
          onClick={() => void toggleEnabled()}
          title={provider.enabled ? "Disable provider" : "Enable provider"}
          aria-label="Toggle provider"
        />
      </div>

      <div className="row">
        <div className="field grow">
          <label>Display name</label>
          <input className="input sm" value={name} onChange={(e) => setName(e.target.value)} />
        </div>
        {!provider.builtin && (
          <div className="field" style={{ flex: "0 0 150px" }}>
            <label>API type</label>
            <select className="select sm" value={kind} onChange={(e) => setKind(e.target.value)}>
              <option value="openai">OpenAI-compatible</option>
              <option value="anthropic">Anthropic</option>
              <option value="gemini">Google Gemini</option>
            </select>
          </div>
        )}
      </div>

      <div className="field">
        <label>Base URL {provider.requires_key ? "" : "(local endpoints may use http://127.0.0.1)"}</label>
        <input
          className="input sm mono"
          placeholder="https://api.example.com/v1"
          value={baseUrl}
          onChange={(e) => setBaseUrl(e.target.value)}
        />
      </div>

      {dirty && (
        <div className="row">
          <button type="button" className="btn primary sm" onClick={() => void save()} disabled={saving}>
            {saving ? <Loader2 size={13} className="spin" /> : <Save size={13} />}
            Save changes
          </button>
          <button
            type="button"
            className="btn ghost sm"
            onClick={() => {
              setName(provider.name);
              setBaseUrl(provider.base_url);
              setKind(provider.kind);
            }}
          >
            Reset
          </button>
        </div>
      )}

      <div className="field">
        <label>API key (stored in the Linux Secret Service keyring)</label>
        {provider.has_key ? (
          <div className="row">
            <span className="badge green"><CheckCircle2 size={11} /> Key stored</span>
            <span className="grow" />
            <button type="button" className="btn sm danger" onClick={() => void removeKey()} disabled={keyBusy}>
              Remove key
            </button>
          </div>
        ) : (
          <div className="row">
            <input
              className="input sm grow"
              type="password"
              placeholder={provider.requires_key ? "Paste API key" : "No key needed for local endpoints"}
              value={keyInput}
              onChange={(e) => setKeyInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") void saveKey();
              }}
            />
            <button type="button" className="btn sm primary" onClick={() => void saveKey()} disabled={keyBusy || !keyInput.trim()}>
              {keyBusy ? <Loader2 size={13} className="spin" /> : <KeyRound size={13} />}
              Save key
            </button>
          </div>
        )}
        {provider.has_key && (
          <div className="row" style={{ marginTop: 4 }}>
            <input
              className="input sm grow"
              type="password"
              placeholder="Replace key…"
              value={keyInput}
              onChange={(e) => setKeyInput(e.target.value)}
            />
            <button type="button" className="btn sm" onClick={() => void saveKey()} disabled={keyBusy || !keyInput.trim()}>
              Replace
            </button>
          </div>
        )}
      </div>

      <div className="field">
        <div className="row">
          <label className="grow">Models ({provider.models.length}) — click one to make it the default</label>
          <button type="button" className="btn sm" onClick={() => void fetchModels()} disabled={fetching}>
            <RefreshCw size={12} className={fetching ? "spin" : ""} /> Fetch models
          </button>
        </div>
        <div className="model-chips">
          {provider.models.length === 0 && <span className="small muted">No models yet. Fetch them or add a custom model in the chat picker.</span>}
          {provider.models.map((m) => {
            const isDefaultModel = isDefault && m === defaultModel;
            return (
              <button
                key={m}
                type="button"
                className={`model-chip ${isDefaultModel ? "default" : ""}`}
                title={isDefaultModel ? "Current default model" : "Set as default model"}
                onClick={() => {
                  void app
                    .setDefaultModel(provider.id, m)
                    .then(() => app.toast(`Default model set to ${provider.name} · ${m}`, "success"))
                    .catch((e) => setError(errorMessage(e)));
                }}
              >
                {m}
              </button>
            );
          })}
        </div>
      </div>

      {error && (
        <div className="banner error small">
          <AlertTriangle size={13} />
          <span className="grow">{error}</span>
        </div>
      )}

      {!provider.builtin && (
        <div className="row">
          <span className="grow" />
          <button type="button" className="btn sm danger" onClick={() => void remove()}>
            <Trash2 size={13} /> Delete provider
          </button>
        </div>
      )}
    </div>
  );
}

export function SettingsPage() {
  const [picked, setPicked] = useState<string | null>(null);
  const app = useApp();
  const [custom, setCustom] = useState({ name: "", kind: "openai", base_url: "", enabled: true });
  const [adding, setAdding] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [health, setHealth] = useState<{ ok: number; warnings: number; failures: number } | null>(null);

  const updateProvider = (p: ProviderInfo) => {
    void app.refreshProviders();
    // Optimistically reflect the change immediately.
    void p;
  };

  const addCustom = async () => {
    if (!custom.name.trim() || !custom.base_url.trim()) {
      setError("Name and base URL are required.");
      return;
    }
    setAdding(true);
    setError(null);
    try {
      const saved = await api.saveProvider({
        id: null,
        name: custom.name.trim(),
        kind: custom.kind,
        base_url: custom.base_url.trim(),
        enabled: custom.enabled,
      });
      await app.refreshProviders();
      setCustom({ name: "", kind: "openai", base_url: "", enabled: true });
      app.toast(`Provider ${saved.name} added`, "success");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setAdding(false);
    }
  };

  useEffect(() => {
    api
      .runDiagnostics()
      .then((r) => setHealth({ ok: r.ok, warnings: r.warnings, failures: r.failures }))
      .catch(() => setHealth(null));
  }, []);

  const defaultProvider = app.providers.find((p) => p.id === app.defaultProvider);
  const readyCount = app.providers.filter((p) => p.enabled && (p.has_key || !p.requires_key)).length;

  return (
    <div className="page settings-page">
      <div className="page-header">
        <div>
          <h1>Settings</h1>
          <p>Connect model providers, manage API keys and choose the default model used by chat and AI review.</p>
        </div>
      </div>

      <div className="settings-stats">
        <div className="card settings-stat">
          <div className="settings-stat-head">
            <ShieldCheck size={15} style={{ color: "var(--success)" }} />
            <span>Default model</span>
          </div>
          <div className="settings-stat-value truncate" title={app.defaultModel || undefined}>
            {defaultProvider && app.defaultModel ? app.defaultModel : "Not set"}
          </div>
          <div className="small muted">
            {defaultProvider
              ? `${defaultProvider.name} · used by chat and AI review`
              : "Pick a provider and model below to set a default."}
          </div>
        </div>

        <div className="card settings-stat">
          <div className="settings-stat-head">
            <KeyRound size={15} style={{ color: "var(--accent-2)" }} />
            <span>Providers</span>
          </div>
          <div className="settings-stat-value">{readyCount}/{app.providers.length} ready</div>
          <div className="small muted">API keys live in the Linux Secret Service keyring under dev.kelmis.desktop, never in SQLite or logs.</div>
        </div>

        <div className="card settings-stat">
          <div className="settings-stat-head">
            <CheckCircle2 size={15} style={{ color: health?.failures ? "var(--danger)" : "var(--success)" }} />
            <span>Environment</span>
          </div>
          <div className="settings-stat-value">{health ? `${health.ok} checks passed` : "Not checked"}</div>
          <div className="small muted">
            {health ? `${health.warnings} warnings, ${health.failures} failed` : "Check runtimes, Git, shell, keyring and disk health."}
          </div>
          <div className="row">
            <button type="button" className="btn sm" onClick={() => app.navigate("diagnostics")}>Open diagnostics</button>
            <button type="button" className="btn sm ghost" onClick={() => app.navigate("dashboard")}>Telemetry</button>
          </div>
        </div>
      </div>

      <div className="settings-grid">
        <section className="settings-main">
          <div className="settings-section-head">
            <div>
              <h2>Model providers</h2>
              <p className="small muted">Click a provider to manage its endpoint, API key and models.</p>
            </div>
            <span className="small muted">{app.providers.length} configured</span>
          </div>
          <div className="settings-provider-list">
            {app.providers.map((p) => {
              const isOpen = p.id === picked;
              const ready = p.enabled && (p.has_key || !p.requires_key);
              return (
                <div key={p.id} className={`settings-provider ${isOpen ? "open" : ""} ${p.enabled ? "" : "disabled"}`}>
                  <button
                    type="button"
                    className="settings-provider-row"
                    onClick={() => setPicked(isOpen ? null : p.id)}
                    aria-expanded={isOpen}
                  >
                    <span className={`dot ${ready ? "done" : ""}`} />
                    <span className="settings-provider-name truncate">{p.name}</span>
                    <span className="settings-provider-tags">
                      <span className="badge">{kindLabel(p.kind)}</span>
                      {p.builtin ? <span className="badge">built-in</span> : <span className="badge purple">custom</span>}
                    </span>
                    <span className="settings-provider-meta">{p.models.length} models</span>
                    <span className={`settings-provider-status ${ready ? "ok" : p.requires_key && !p.has_key ? "warn" : ""}`}>
                      {p.has_key ? "Key saved" : p.requires_key ? "No key" : "No key needed"}
                    </span>
                    <ChevronDown size={15} className={`settings-provider-chevron ${isOpen ? "open" : ""}`} />
                  </button>
                  {isOpen && (
                    <ProviderCard
                      provider={p}
                      isDefault={p.id === app.defaultProvider}
                      defaultModel={app.defaultModel}
                      onUpdated={updateProvider}
                      onDeleted={() => void app.refreshProviders()}
                    />
                  )}
                </div>
              );
            })}
          </div>
        </section>

        <aside className="settings-side">
          <div className="card settings-add-card">
            <div className="settings-section-head">
              <div>
                <h2>Add a custom provider</h2>
                <p className="small muted">Any OpenAI-compatible, Anthropic or Gemini endpoint. Local servers can use http://127.0.0.1:port.</p>
              </div>
            </div>
            <div className="field">
              <label>Name</label>
              <input
                className="input sm"
                placeholder="LM Studio (local)"
                value={custom.name}
                onChange={(e) => setCustom({ ...custom, name: e.target.value })}
              />
            </div>
            <div className="field">
              <label>API type</label>
              <select className="select sm" value={custom.kind} onChange={(e) => setCustom({ ...custom, kind: e.target.value })}>
                <option value="openai">OpenAI-compatible</option>
                <option value="anthropic">Anthropic</option>
                <option value="gemini">Google Gemini</option>
              </select>
            </div>
            <div className="field">
              <label>Base URL</label>
              <input
                className="input sm mono"
                placeholder="http://127.0.0.1:1234/v1"
                value={custom.base_url}
                onChange={(e) => setCustom({ ...custom, base_url: e.target.value })}
              />
            </div>
            {error && (
              <div className="banner error small">
                <AlertTriangle size={13} />
                <span className="grow">{error}</span>
              </div>
            )}
            <button type="button" className="btn primary" onClick={() => void addCustom()} disabled={adding}>
              {adding ? <Loader2 size={14} className="spin" /> : <Plus size={14} />}
              Add provider
            </button>
          </div>

          <div className="card settings-note">
            <div className="settings-stat-head">
              <ShieldCheck size={15} style={{ color: "var(--success)" }} />
              <span>Security</span>
            </div>
            <p className="small muted">
              Keys are stored in the Linux Secret Service (keyring) and never written to the SQLite database or logs.
              Remote endpoints must use HTTPS. Local endpoints may use http://127.0.0.1.
            </p>
            <button type="button" className="btn sm ghost" onClick={() => app.navigate("audit")}>View audit log</button>
          </div>
        </aside>
      </div>
    </div>
  );
}
