import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type PointerEvent as ReactPointerEvent } from "react";
import CodeMirror from "@uiw/react-codemirror";
import { oneDark } from "@codemirror/theme-one-dark";
import type { Extension } from "@codemirror/state";
import { javascript } from "@codemirror/lang-javascript";
import { python } from "@codemirror/lang-python";
import { rust } from "@codemirror/lang-rust";
import { html } from "@codemirror/lang-html";
import { css } from "@codemirror/lang-css";
import { json } from "@codemirror/lang-json";
import { markdown } from "@codemirror/lang-markdown";
import { java } from "@codemirror/lang-java";
import { xml } from "@codemirror/lang-xml";
import { yaml } from "@codemirror/lang-yaml";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  Code2,
  ExternalLink,
  Eye,
  FilePlus,
  PanelRightClose,
  PanelRightOpen,
  FileText,
  Play,
  RefreshCw,
  Save,
  Search,
  Square,
  Trash2,
  X,
} from "lucide-react";
import {
  api,
  errorMessage,
  type FileContent,
  type PreviewInfo,
} from "../lib/api";
import { useApp } from "../lib/ctx";
import { formatBytes } from "../lib/format";
import { Modal } from "../components/Modal";

function languageExtension(language: string): Extension[] {
  switch (language) {
    case "javascript":
      return [javascript({ jsx: true })];
    case "typescript":
      return [javascript({ jsx: true, typescript: true })];
    case "python":
      return [python()];
    case "rust":
      return [rust()];
    case "html":
      return [html()];
    case "css":
      return [css()];
    case "json":
      return [json()];
    case "markdown":
      return [markdown()];
    case "java":
      return [java()];
    case "xml":
      return [xml()];
    case "yaml":
      return [yaml()];
    default:
      return [];
  }
}

export function EditorPage() {
  const app = useApp();
  const projectId = app.activeProject?.id ?? null;
  const [files, setFiles] = useState<string[]>([]);
  const [filter, setFilter] = useState("");
  const [activeFile, setActiveFile] = useState<FileContent | null>(null);
  const [editorText, setEditorText] = useState("");
  const [dirty, setDirty] = useState(false);
  const [loadingFile, setLoadingFile] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [pendingOpen, setPendingOpen] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const [newPath, setNewPath] = useState("");
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [preview, setPreview] = useState<PreviewInfo | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [previewKey, setPreviewKey] = useState(0);
  const [previewOpen, setPreviewOpen] = useState(() => localStorage.getItem("kelmis.preview.open") === "1");
  const [previewMin, setPreviewMin] = useState(false);
  const [previewWidth, setPreviewWidth] = useState(() => {
    const saved = Number(localStorage.getItem("kelmis.preview.width"));
    return Number.isFinite(saved) && saved >= 20 && saved <= 65 ? saved : 34;
  });
  const layoutRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    try {
      localStorage.setItem("kelmis.preview.width", String(Math.round(previewWidth)));
    } catch {
      // storage unavailable
    }
  }, [previewWidth]);

  // Leaving the Editor page stops the local preview server instead of leaving it running in the background.
  useEffect(
    () => () => {
      void api.stopPreview().catch(() => undefined);
    },
    [],
  );

  const activeRef = useRef<FileContent | null>(null);
  activeRef.current = activeFile;
  const dirtyRef = useRef(false);
  dirtyRef.current = dirty;
  const textRef = useRef("");
  textRef.current = editorText;

  const refreshFiles = useCallback(async () => {
    if (!projectId) return;
    try {
      setFiles(await api.listWorkspaceFiles(projectId));
    } catch (e) {
      setError(errorMessage(e));
    }
  }, [projectId]);

  useEffect(() => {
    setFiles([]);
    setActiveFile(null);
    setEditorText("");
    setDirty(false);
    setError(null);
    setPreview(null);
    setCreating(false);
    setFilter("");
    void api.stopPreview().catch(() => undefined);
    if (projectId) void refreshFiles();
  }, [projectId, refreshFiles]);

  const openFile = useCallback(
    async (relative: string) => {
      if (!projectId) return;
      setLoadingFile(true);
      setError(null);
      try {
        const content = await api.readWorkspaceFile(projectId, relative);
        setActiveFile(content);
        setEditorText(content.text);
        setDirty(false);
      } catch (e) {
        setError(errorMessage(e));
      } finally {
        setLoadingFile(false);
      }
    },
    [projectId],
  );

  const requestOpen = (relative: string) => {
    if (relative === activeFile?.relative) return;
    if (dirtyRef.current) {
      setPendingOpen(relative);
      return;
    }
    void openFile(relative);
  };

  // "Open file" picked from the global search palette (mount or already-open editor).
  useEffect(() => {
    if (!projectId) return;
    const openFromSearch = (path: string | null) => {
      if (!path) return;
      sessionStorage.removeItem("kelmis.pendingFile");
      requestOpen(path);
    };
    openFromSearch(sessionStorage.getItem("kelmis.pendingFile"));
    const onOpen = (e: Event) => openFromSearch((e as CustomEvent<string>).detail);
    window.addEventListener("kelmis:open-file", onOpen);
    return () => window.removeEventListener("kelmis:open-file", onOpen);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [projectId]);

  const save = useCallback(async () => {
    const file = activeRef.current;
    if (!file || !projectId || saving) return;
    setSaving(true);
    setError(null);
    try {
      const result = await api.writeWorkspaceFile(projectId, file.relative, textRef.current, file.encoding, file.eol);
      const updated = { ...file, text: textRef.current, size: result.size };
      setActiveFile(updated);
      setDirty(false);
      app.toast(`Saved ${file.relative}`, "success");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setSaving(false);
    }
  }, [projectId, saving, app]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        if (activeRef.current) void save();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [save]);

  const createFile = async () => {
    if (!projectId || !newPath.trim()) return;
    setError(null);
    try {
      const created = await api.createWorkspaceFile(projectId, newPath.trim());
      setCreating(false);
      setNewPath("");
      await refreshFiles();
      setActiveFile(created);
      setEditorText(created.text);
      setDirty(false);
      app.toast(`Created ${created.relative}`, "success");
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  const deleteFile = async () => {
    if (!projectId || !activeFile) return;
    setConfirmDelete(false);
    try {
      await api.deleteWorkspaceFile(projectId, activeFile.relative);
      app.toast(`Deleted ${activeFile.relative}`, "info");
      setActiveFile(null);
      setEditorText("");
      setDirty(false);
      await refreshFiles();
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  const startPreview = async () => {
    if (!projectId) return;
    setPreviewLoading(true);
    setError(null);
    try {
      const info = await api.startPreview(projectId);
      setPreview(info);
      setPreviewKey((k) => k + 1);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setPreviewLoading(false);
    }
  };

  const stopPreview = async () => {
    try {
      await api.stopPreview();
    } catch {
      // ignore
    }
    setPreview(null);
  };

  const startPreviewDrag = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const rect = layoutRef.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0) return;
    const startX = e.clientX;
    const startWidth = previewWidth;
    const onMove = (ev: PointerEvent) => {
      const delta = ((startX - ev.clientX) / rect.width) * 100;
      setPreviewWidth(Math.min(65, Math.max(20, startWidth + delta)));
    };
    const onUp = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      document.body.classList.remove("resizing");
    };
    document.body.classList.add("resizing");
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
  };

  const togglePreview = () => {
    const next = !previewOpen;
    setPreviewOpen(next);
    setPreviewMin(false);
    try {
      localStorage.setItem("kelmis.preview.open", next ? "1" : "");
    } catch {
      // storage unavailable
    }
    if (!next && preview) void stopPreview();
  };

  const filteredFiles = useMemo(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return files;
    return files.filter((f) => f.toLowerCase().includes(q));
  }, [files, filter]);

  const extensions = useMemo(
    () => (activeFile ? languageExtension(activeFile.language) : []),
    [activeFile],
  );

  if (!app.activeProject) {
    return (
      <div className="page">
        <div className="empty-state">
          <Code2 size={36} style={{ color: "var(--accent)" }} />
          <h3>No workspace selected</h3>
          <p>Add a workspace folder from the top bar to edit files and preview your site locally.</p>
        </div>
      </div>
    );
  }

  return (
    <div
      ref={layoutRef}
      className={`editor-layout ${previewOpen ? (previewMin ? "with-preview preview-min" : "with-preview") : ""}`}
      style={previewOpen ? ({ "--preview-width": `${previewWidth}%` } as CSSProperties) : undefined}
    >
      <aside className="file-pane">
        <div className="file-pane-head">
          <div className="row">
            <span style={{ fontWeight: 700, fontSize: 13 }} className="grow">Files</span>
            <button
              type="button"
              className="btn ghost icon sm"
              title="Refresh files"
              onClick={() => void refreshFiles()}
            >
              <RefreshCw size={13} />
            </button>
            <button
              type="button"
              className="btn ghost icon sm"
              title="New file"
              onClick={() => {
                setCreating((v) => !v);
                setNewPath("");
              }}
            >
              <FilePlus size={14} />
            </button>
          </div>
          {creating && (
            <div className="row">
              <input
                className="input sm mono grow"
                placeholder="src/new-file.ts"
                value={newPath}
                onChange={(e) => setNewPath(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") void createFile();
                  if (e.key === "Escape") setCreating(false);
                }}
                autoFocus
              />
              <button type="button" className="btn sm primary" onClick={() => void createFile()} disabled={!newPath.trim()}>
                Add
              </button>
            </div>
          )}
          <div className="row" style={{ position: "relative" }}>
            <Search size={13} style={{ position: "absolute", left: 9, color: "var(--muted)" }} />
            <input
              className="input sm grow"
              style={{ paddingLeft: 27 }}
              placeholder="Filter files…"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
            />
          </div>
        </div>
        <div className="file-list">
          {filteredFiles.length === 0 && (
            <div className="small muted" style={{ padding: "8px 6px" }}>
              {files.length === 0 ? "No editable files found in this workspace." : "No files match the filter."}
            </div>
          )}
          {filteredFiles.map((f) => (
            <button
              key={f}
              type="button"
              className={`file-item ${activeFile?.relative === f ? "active" : ""}`}
              onClick={() => requestOpen(f)}
              title={f}
            >
              <FileText size={13} style={{ flex: "0 0 auto", opacity: 0.7 }} />
              <span className="fi-name">{f}</span>
            </button>
          ))}
        </div>
      </aside>

      <section className="editor-pane">
        <div className="editor-toolbar">
          {activeFile ? (
            <>
              <FileText size={14} style={{ color: "var(--accent-2)", flex: "0 0 auto" }} />
              <span className="file-path grow" title={activeFile.relative}>
                {activeFile.relative}
                {dirty && <span style={{ color: "var(--warn)" }}> ●</span>}
              </span>
              <span className="badge">{activeFile.language}</span>
              <span className="badge">{activeFile.encoding}</span>
              <span className="badge">{activeFile.eol === "\r\n" ? "CRLF" : "LF"}</span>
              <span className="small muted">{formatBytes(activeFile.size)}</span>
              <button
                type="button"
                className="btn primary sm"
                onClick={() => void save()}
                disabled={!dirty || saving}
                title="Save (Ctrl+S)"
              >
                <Save size={13} /> {saving ? "Saving…" : "Save"}
              </button>
              <button
                type="button"
                className="btn ghost icon sm"
                title="Delete file"
                onClick={() => setConfirmDelete(true)}
              >
                <Trash2 size={14} />
              </button>
            </>
          ) : (
            <span className="small muted grow">No file open — pick one from the left.</span>
          )}
          <button
            type="button"
            className={`btn sm ${previewOpen ? "primary" : ""}`}
            onClick={togglePreview}
            title={previewOpen ? "Hide live preview" : "Show live preview"}
          >
            <Eye size={13} /> Preview
            {previewOpen && <span className={`preview-dot ${preview ? "live" : ""}`} aria-hidden="true" />}
          </button>
        </div>
        {error && (
          <div className="banner error" style={{ margin: "8px 12px 0" }}>
            <span className="grow">{error}</span>
            <button type="button" className="btn ghost sm" onClick={() => setError(null)}>Dismiss</button>
          </div>
        )}
        <div className="editor-host">
          {activeFile ? (
            <CodeMirror
              value={editorText}
              height="100%"
              theme={oneDark}
              extensions={extensions}
              onChange={(value) => {
                setEditorText(value);
                setDirty(value !== activeRef.current?.text);
              }}
            />
          ) : (
            <div className="empty-state">
              <Code2 size={34} style={{ color: "var(--accent)" }} />
              <h3>{loadingFile ? "Opening file…" : "Select a file to edit"}</h3>
              <p>Changes are saved back to disk with the original encoding and line endings preserved.</p>
            </div>
          )}
        </div>
      </section>

      {previewOpen && (
      <section className={`preview-pane ${previewMin ? "minimized" : ""}`}>
        {previewMin ? (
          <button
            type="button"
            className="preview-restore"
            onClick={() => setPreviewMin(false)}
            title="Expand live preview"
            aria-label="Expand live preview"
          >
            <PanelRightOpen size={15} />
            <span>Preview</span>
          </button>
        ) : (
        <>
        <div
          className="preview-splitter"
          role="separator"
          aria-orientation="vertical"
          title="Drag to resize preview · double-click to reset"
          onPointerDown={startPreviewDrag}
          onDoubleClick={() => setPreviewWidth(34)}
        />
        <div className="preview-toolbar">
          <Eye size={15} style={{ color: "var(--accent-2)" }} />
          <span style={{ fontWeight: 650, fontSize: 13 }}>Live preview</span>
          <span className="preview-url" title={preview?.url}>
            {preview ? preview.url : "Local server · 127.0.0.1"}
          </span>
          {preview ? (
            <>
              <button
                type="button"
                className="btn ghost icon sm"
                title="Reload preview"
                onClick={() => setPreviewKey((k) => k + 1)}
              >
                <RefreshCw size={13} />
              </button>
              <button
                type="button"
                className="btn ghost icon sm"
                title="Open in browser"
                onClick={() => void openUrl(preview.url).catch((e) => app.toast(errorMessage(e), "error"))}
              >
                <ExternalLink size={13} />
              </button>
              <button type="button" className="btn danger sm" onClick={() => void stopPreview()} title="Stop server">
                <Square size={12} /> Stop
              </button>
            </>
          ) : (
            <button type="button" className="btn primary sm" onClick={() => void startPreview()} disabled={previewLoading}>
              <Play size={13} /> {previewLoading ? "Starting…" : "Start"}
            </button>
          )}
          <button
            type="button"
            className="btn ghost icon sm preview-minimize"
            onClick={() => setPreviewMin(true)}
            title="Minimize preview"
            aria-label="Minimize preview"
          >
            <PanelRightClose size={14} />
          </button>
          <button type="button" className="btn ghost icon sm preview-close" onClick={togglePreview} title="Close preview" aria-label="Close preview">
            <X size={13} />
          </button>
        </div>
        <div className="preview-frame-wrap">
          {preview ? (
            <iframe
              key={previewKey}
              src={preview.url}
              title="Live preview"
              sandbox="allow-scripts allow-same-origin allow-forms allow-modals allow-popups"
            />
          ) : (
            <div className="empty-state" style={{ background: "var(--panel)", color: "var(--muted)" }}>
              <Eye size={30} style={{ color: "var(--accent)" }} />
              <h3>Preview your workspace</h3>
              <p>
                Starts a local HTTP server bound to 127.0.0.1 for the active workspace. Open <span className="mono">index.html</span>{" "}
                or any file in the workspace.
              </p>
            </div>
          )}
        </div>
        </>
        )}
      </section>
      )}

      {pendingOpen && (
        <Modal
          title="Discard unsaved changes?"
          onClose={() => setPendingOpen(null)}
          footer={
            <>
              <button type="button" className="btn" onClick={() => setPendingOpen(null)}>Cancel</button>
              <button
                type="button"
                className="btn danger"
                onClick={() => {
                  const target = pendingOpen;
                  setPendingOpen(null);
                  void openFile(target);
                }}
              >
                Discard & open
              </button>
            </>
          }
        >
          <p className="small" style={{ margin: 0, color: "var(--text-soft)" }}>
            <span className="mono">{activeFile?.relative}</span> has unsaved changes. Opening another file will discard them.
          </p>
        </Modal>
      )}

      {confirmDelete && activeFile && (
        <Modal
          title="Delete file?"
          onClose={() => setConfirmDelete(false)}
          footer={
            <>
              <button type="button" className="btn" onClick={() => setConfirmDelete(false)}>Cancel</button>
              <button type="button" className="btn danger" onClick={() => void deleteFile()}>
                <Trash2 size={14} /> Delete
              </button>
            </>
          }
        >
          <p className="small" style={{ margin: 0, color: "var(--text-soft)" }}>
            This permanently deletes <span className="mono">{activeFile.relative}</span> from the workspace.
          </p>
        </Modal>
      )}
    </div>
  );
}
