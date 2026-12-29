import { useCallback, useEffect, useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  Brain,
  Download,
  Pencil,
  Pin,
  PinOff,
  Plus,
  Search,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import {
  api,
  errorMessage,
  type Memory,
  type MemoryGraph,
  type MemoryGraphNode,
} from "../lib/api";
import { useApp } from "../lib/ctx";
import { relativeTime } from "../lib/format";
import { MemoryGraphView } from "../components/MemoryGraphView";

const CATEGORIES: Array<{ id: string; label: string }> = [
  { id: "user", label: "About you" },
  { id: "preference", label: "Preference" },
  { id: "project", label: "Project" },
  { id: "fact", label: "Fact" },
  { id: "workflow", label: "Workflow" },
];

function categoryLabel(id: string): string {
  return CATEGORIES.find((c) => c.id === id)?.label ?? id;
}

function categoryColor(id: string): string {
  switch (id) {
    case "user":
      return "cyan";
    case "preference":
      return "purple";
    case "project":
      return "green";
    case "workflow":
      return "yellow";
    default:
      return "";
  }
}

export function MemoryPage() {
  const app = useApp();
  const [memories, setMemories] = useState<Memory[]>([]);
  const [graph, setGraph] = useState<MemoryGraph>({ nodes: [], edges: [] });
  const [search, setSearch] = useState("");
  const [categoryFilter, setCategoryFilter] = useState("all");
  const [text, setText] = useState("");
  const [category, setCategory] = useState("fact");
  const [project, setProject] = useState("");
  const [pinned, setPinned] = useState(false);
  const [editingId, setEditingId] = useState<number | null>(null);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const reload = useCallback(async () => {
    try {
      const [list, g] = await Promise.all([api.listMemories(), api.memoryGraph()]);
      setMemories(list);
      setGraph(g);
    } catch (e) {
      setError(errorMessage(e));
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  const resetForm = () => {
    setText("");
    setCategory("fact");
    setProject("");
    setPinned(false);
    setEditingId(null);
  };

  const save = async () => {
    if (!text.trim()) {
      setError("Memory text cannot be empty.");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      if (editingId !== null) {
        await api.updateMemory(editingId, text, category, project, pinned);
        app.toast("Memory updated", "success");
      } else {
        await api.addMemory(text, category, project, pinned);
        app.toast("Memory saved", "success");
      }
      resetForm();
      await reload();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const startEdit = (m: Memory) => {
    setEditingId(m.id);
    setText(m.text);
    setCategory(m.category);
    setProject(m.project);
    setPinned(m.pinned);
    setError(null);
  };

  const remove = async (id: number) => {
    try {
      await api.deleteMemory(id);
      if (selectedId === id) setSelectedId(null);
      if (editingId === id) resetForm();
      await reload();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const togglePin = async (m: Memory) => {
    try {
      await api.updateMemory(m.id, m.text, m.category, m.project, !m.pinned);
      await reload();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const exportVault = async () => {
    try {
      const dir = await open({ directory: true, multiple: false, title: "Choose your Obsidian vault folder" });
      if (typeof dir !== "string") return;
      const result = await api.exportObsidian(dir);
      app.toast(`Exported ${result.notes} notes (${result.files} files) to ${result.dir}`, "success");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const importVault = async () => {
    try {
      const dir = await open({ directory: true, multiple: false, title: "Choose an Obsidian folder to import" });
      if (typeof dir !== "string") return;
      const result = await api.importObsidian(dir);
      app.toast(`Imported ${result.imported} notes, skipped ${result.skipped}`, "success");
      await reload();
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return memories.filter((m) => {
      if (categoryFilter !== "all" && m.category !== categoryFilter) return false;
      if (!q) return true;
      return (
        m.text.toLowerCase().includes(q) ||
        m.category.toLowerCase().includes(q) ||
        m.project.toLowerCase().includes(q)
      );
    });
  }, [memories, search, categoryFilter]);

  const onSelectNode = (node: MemoryGraphNode) => {
    if (node.fact_id !== null) {
      setSelectedId(node.fact_id);
      setCategoryFilter("all");
      setSearch("");
    }
  };

  return (
    <div className="page no-pad" style={{ padding: "18px 20px" }}>
      <div className="memory-layout">
        <div className="memory-left">
          <div className="card" style={{ display: "flex", flexDirection: "column", gap: 9 }}>
            <div className="row">
              <Brain size={16} style={{ color: "var(--accent-2)" }} />
              <strong className="grow">{editingId !== null ? "Edit memory" : "Add a memory"}</strong>
              {editingId !== null && (
                <button type="button" className="btn ghost sm" onClick={resetForm}>
                  <X size={12} /> Cancel
                </button>
              )}
            </div>
            <textarea
              className="textarea"
              style={{ minHeight: 72 }}
              placeholder="e.g. Prefer concise answers with code first. Link notes with [[Other note]]."
              value={text}
              onChange={(e) => setText(e.target.value)}
            />
            <div className="row">
              <select className="select sm" value={category} onChange={(e) => setCategory(e.target.value)} style={{ flex: "0 0 130px" }}>
                {CATEGORIES.map((c) => (
                  <option key={c.id} value={c.id}>{c.label}</option>
                ))}
              </select>
              <input
                className="input sm grow"
                placeholder="Project (optional)"
                value={project}
                onChange={(e) => setProject(e.target.value)}
              />
              <label className="row small" style={{ gap: 5, cursor: "pointer", whiteSpace: "nowrap" }}>
                <input type="checkbox" checked={pinned} onChange={(e) => setPinned(e.target.checked)} />
                Pin
              </label>
            </div>
            {error && (
              <div className="banner error small">
                <AlertTriangle size={13} />
                <span className="grow">{error}</span>
              </div>
            )}
            <div className="row">
              <button type="button" className="btn primary grow" onClick={() => void save()} disabled={busy || !text.trim()}>
                {editingId !== null ? <Pencil size={14} /> : <Plus size={14} />}
                {editingId !== null ? "Save changes" : "Save memory"}
              </button>
              <span className="small muted">{text.length}/2000</span>
            </div>
            <div className="small muted">
              Pinned memories are included in chat context automatically. Use <span className="mono">[[Note title]]</span> to link notes in the graph.
            </div>
          </div>

          <div className="row">
            <div className="row grow" style={{ position: "relative" }}>
              <Search size={13} style={{ position: "absolute", left: 9, color: "var(--muted)" }} />
              <input
                className="input sm grow"
                style={{ paddingLeft: 27 }}
                placeholder="Search memories…"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
              />
            </div>
            <select className="select sm" value={categoryFilter} onChange={(e) => setCategoryFilter(e.target.value)} style={{ flex: "0 0 120px" }}>
              <option value="all">All ({memories.length})</option>
              {CATEGORIES.map((c) => (
                <option key={c.id} value={c.id}>{c.label}</option>
              ))}
            </select>
          </div>

          <div className="memory-list">
            {filtered.length === 0 && (
              <div className="small muted" style={{ padding: "8px 2px" }}>
                {memories.length === 0 ? "No memories yet. Save your first note above." : "No memories match your filter."}
              </div>
            )}
            {filtered.map((m) => (
              <div
                key={m.id}
                className={`memory-card ${selectedId === m.id ? "selected" : ""}`}
                onClick={() => setSelectedId(m.id)}
              >
                <div className="mc-text">{m.text}</div>
                <div className="mc-foot">
                  <span className={`badge ${categoryColor(m.category)}`}>{categoryLabel(m.category)}</span>
                  {m.project && <span className="badge">project: {m.project}</span>}
                  {m.pinned && <span className="badge yellow"><Pin size={10} /> pinned</span>}
                  <span className="small muted">{relativeTime(m.updated)}</span>
                  <span className="grow" />
                  <button
                    type="button"
                    className="btn ghost icon sm"
                    title={m.pinned ? "Unpin" : "Pin to chat context"}
                    onClick={(e) => {
                      e.stopPropagation();
                      void togglePin(m);
                    }}
                  >
                    {m.pinned ? <PinOff size={13} /> : <Pin size={13} />}
                  </button>
                  <button
                    type="button"
                    className="btn ghost icon sm"
                    title="Edit"
                    onClick={(e) => {
                      e.stopPropagation();
                      startEdit(m);
                    }}
                  >
                    <Pencil size={13} />
                  </button>
                  <button
                    type="button"
                    className="btn ghost icon sm"
                    title="Delete"
                    onClick={(e) => {
                      e.stopPropagation();
                      void remove(m.id);
                    }}
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
              </div>
            ))}
          </div>
        </div>

        <div className="memory-graph-wrap">
          <div className="memory-graph-head">
            <Brain size={16} style={{ color: "var(--accent)" }} />
            <strong>Memory graph</strong>
            <span className="badge">{graph.nodes.filter((n) => n.kind === "note").length} notes</span>
            <span className="badge">{graph.edges.length} links</span>
            <span className="grow" />
            <button type="button" className="btn sm" onClick={() => void exportVault()} title="Write Markdown notes into an Obsidian vault">
              <Download size={13} /> Export to Obsidian
            </button>
            <button type="button" className="btn sm" onClick={() => void importVault()} title="Import Markdown notes from an Obsidian folder">
              <Upload size={13} /> Import from Obsidian
            </button>
          </div>
          <div className="memory-graph-canvas">
            <MemoryGraphView graph={graph} selectedFactId={selectedId} onSelect={onSelectNode} />
          </div>
        </div>
      </div>
    </div>
  );
}
