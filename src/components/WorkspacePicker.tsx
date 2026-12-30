import { useEffect, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { Check, ChevronDown, FolderOpen, FolderPlus, Trash2 } from "lucide-react";
import { api, errorMessage } from "../lib/api";
import { useApp } from "../lib/ctx";

export function WorkspacePicker() {
  const app = useApp();
  const [openMenu, setOpenMenu] = useState(false);
  const [busy, setBusy] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!openMenu) return;
    const onDown = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) setOpenMenu(false);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [openMenu]);

  const addWorkspace = async () => {
    try {
      const picked = await open({ directory: true, multiple: false, title: "Choose a workspace folder" });
      if (typeof picked !== "string") return;
      setBusy(true);
      const project = await api.addProject(picked);
      await api.setActiveProject(project.id);
      await app.refreshBootstrap();
      app.toast(`Workspace added: ${project.name}`, "success");
      setOpenMenu(false);
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setBusy(false);
    }
  };

  const select = async (id: string) => {
    try {
      await api.setActiveProject(id);
      await app.refreshBootstrap();
      setOpenMenu(false);
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const remove = async (id: string, name: string) => {
    try {
      await api.removeProject(id);
      await app.refreshBootstrap();
      app.toast(`Removed workspace ${name} (files were not touched)`, "info");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const active = app.activeProject;

  return (
    <div className="workspace-picker" ref={rootRef}>
      <button type="button" className="btn sm" onClick={() => void addWorkspace()} disabled={busy} title="Add workspace folder">
        <FolderPlus size={13} /> <span className="ws-add-label">Add</span>
      </button>
      <button type="button" className="workspace-btn" onClick={() => setOpenMenu((v) => !v)} title={active?.path ?? "Choose a workspace"}>
        <FolderOpen size={15} style={{ color: "var(--accent-2)", flex: "0 0 auto" }} />
        <span className="ws-name truncate">{active?.name ?? "No workspace"}</span>
        {active && <span className="ws-path truncate">{active.path}</span>}
        <ChevronDown size={14} style={{ color: "var(--muted)", flex: "0 0 auto" }} />
      </button>
      {openMenu && (
        <div className="popover">
          {app.projects.length === 0 && (
            <div className="small muted" style={{ padding: "8px 9px" }}>
              No workspaces yet. Add a project folder to unlock Git, Editor, Preview and Agents.
            </div>
          )}
          {app.projects.map((p) => (
            <div key={p.id} className={`popover-item ${p.id === active?.id ? "active" : ""}`} style={{ padding: 0 }}>
              <button
                type="button"
                className="grow"
                onClick={() => void select(p.id)}
                style={{ display: "flex", alignItems: "center", gap: 8, padding: "8px 9px", background: "transparent", border: "none", textAlign: "left", color: "inherit", minWidth: 0 }}
              >
                {p.id === active?.id ? <Check size={14} /> : <span style={{ width: 14 }} />}
                <span className="grow" style={{ minWidth: 0 }}>
                  <span className="truncate" style={{ display: "block", fontWeight: 600 }}>{p.name}</span>
                  <span className="truncate muted" style={{ display: "block", fontSize: 11 }}>{p.path}</span>
                </span>
              </button>
              <button
                type="button"
                className="btn ghost icon sm"
                title="Remove from Kelmis (does not delete files)"
                onClick={() => void remove(p.id, p.name)}
                style={{ marginRight: 4 }}
              >
                <Trash2 size={13} />
              </button>
            </div>
          ))}
          <div className="popover-sep" />
          <button type="button" className="popover-item" onClick={() => void addWorkspace()} disabled={busy}>
            <FolderPlus size={15} />
            <span>{busy ? "Adding…" : "Add workspace folder…"}</span>
          </button>
        </div>
      )}
    </div>
  );
}
