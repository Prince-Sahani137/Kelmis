import { useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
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

  const shown = app.providers.find((p) => p.id === picked);

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1>Settings</h1>
          <p>Connect model providers, manage API keys and choose the default model used by chat and AI review.</p>
        </div>
      </div>

      <div className="settings-top">
        <div className="card settings-top-card">
          <div className="row" style={{ alignItems: "flex-start", gap: 10 }}>
            <ShieldCheck size={18} style={{ color: "var(--success)", flex: "0 0 auto", marginTop: 2 }} />
            <div className="grow">
              <div style={{ fontWeight: 650 }}>Default model</div>
              <div className="small muted">
                {defaultProvider && app.defaultModel
                  ? `${defaultProvider.name} · ${app.defaultModel}`
                  : "No default model selected yet — pick a provider and model below."}
              </div>
            </div>
          </div>
          <div className="small muted">
            API keys are stored in the Linux Secret Service (keyring) under <span className="mono">dev.kelmis.desktop</span>.
            They are never written to the SQLite database or logs. Remote endpoints must use HTTPS.
          </div>
        </div>
        <div className="card settings-top-card">
          <div className="row wrap" style={{ alignItems: "flex-start", gap: 10 }}>
            <div className="grow">
              <div style={{ fontWeight: 700, fontSize: 15 }}>Setup &amp; environment</div>
              <div className="small muted">
                {health
                  ? `${health.ok} checks passed, ${health.warnings} warnings, ${health.failures} failed — see Diagnostics for details and fixes.`
                  : "Check runtimes, Git, shell, keyring, disk and workspace health."}
              </div>
            </div>
            <div className="row">
              <button type="button" className="btn sm" onClick={() => app.navigate("diagnostics")}>
                Open diagnostics
              </button>
              <button type="button" className="btn sm ghost" onClick={() => app.navigate("dashboard")}>
                Telemetry
              </button>
            </div>
          </div>
        </div>
      </div>

      {/* keys list, freellmapi style: one row per provider, click to open */}
      <div className="keys">
        {app.providers.map((p) => (
          <div key={p.id}>
            <button type="button" className="key-row" onClick={() => setPicked(p.id === picked ? null : p.id)}>
              <span className={`dot ${p.enabled && (p.has_key || !p.requires_key) ? "done" : ""}`} />
              <span>{p.name}</span>
              <span className="muted">{p.models.length} models</span>
              <span className="muted">{p.has_key ? "Key saved" : p.requires_key ? "No key" : "No key needed"}</span>
            </button>
        {/* one provider at a time, the wall of forms was not it */}
        {app.providers.filter((x) => x.id === p.id && p.id === shown?.id).map((p) => (
          <ProviderCard
            key={p.id}
            provider={p}
            isDefault={p.id === app.defaultProvider}
            defaultModel={app.defaultModel}
            onUpdated={updateProvider}
            onDeleted={() => void app.refreshProviders()}
          />
        ))}
          </div>
        ))}
      </div>

      <div className="card" style={{ marginTop: 16, maxWidth: 640, display: "flex", flexDirection: "column", gap: 10 }}>
        <div>
          <div style={{ fontWeight: 700, fontSize: 15 }}>Add a custom provider</div>
          <div className="small muted">Any OpenAI-compatible, Anthropic or Gemini endpoint. For local servers use http://127.0.0.1:port.</div>
        </div>
        <div className="row">
          <div className="field grow">
            <label>Name</label>
            <input
              className="input sm"
              placeholder="LM Studio (local)"
              value={custom.name}
              onChange={(e) => setCustom({ ...custom, name: e.target.value })}
            />
          </div>
          <div className="field" style={{ flex: "0 0 170px" }}>
            <label>API type</label>
            <select className="select sm" value={custom.kind} onChange={(e) => setCustom({ ...custom, kind: e.target.value })}>
              <option value="openai">OpenAI-compatible</option>
              <option value="anthropic">Anthropic</option>
              <option value="gemini">Google Gemini</option>
            </select>
          </div>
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
        <div className="row">
          <button type="button" className="btn primary" onClick={() => void addCustom()} disabled={adding}>
            {adding ? <Loader2 size={14} className="spin" /> : <Plus size={14} />}
            Add provider
          </button>
        </div>
      </div>
    </div>
  );
}
