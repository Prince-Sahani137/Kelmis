import { useEffect, useState } from "react";
import { useApp, type PageId } from "../lib/ctx";
import { Modal } from "./Modal";

// order here = the Ctrl+number shortcut, keep it same as the sidebar
export const PAGES: Array<{ id: PageId; label: string; hint: string }> = [
  { id: "chat", label: "Chat", hint: "Ask AI about your code or anything else" },
  { id: "agents", label: "Agents", hint: "Run multiple coding agents in live panes" },
  { id: "tasks", label: "Tasks", hint: "Queue work for agents, you approve each one" },
  { id: "git", label: "Git", hint: "See what changed and get an AI review" },
  { id: "editor", label: "Editor", hint: "Open, edit and preview your files" },
  { id: "terminal", label: "Terminal", hint: "A real shell inside your workspace" },
  { id: "mcp", label: "MCP", hint: "Plug extra tools into your AI" },
  { id: "skills", label: "Skills & Recipes", hint: "Reusable prompt skills and multi-step workflows" },
  { id: "timemachine", label: "Time Machine", hint: "Snapshot and restore workspace files" },
  { id: "verify", label: "Verification", hint: "Run build, test and lint checks with proof" },
  { id: "dashboard", label: "Telemetry", hint: "Real local usage metrics and headroom" },
  { id: "diagnostics", label: "Diagnostics", hint: "Check runtimes, Git, keyring and setup" },
  { id: "audit", label: "Audit & Activity", hint: "Audit log, approvals, event replay and permissions" },
  { id: "memory", label: "Memory", hint: "Save notes you want the AI to remember" },
  { id: "music", label: "Music", hint: "Play your local tracks while you work" },
  { id: "settings", label: "Settings", hint: "Add AI providers, keys and pick a model" },
];

export function QuickSwitcher() {
  const { navigate } = useApp();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const matches = PAGES.filter((p) => `${p.label} ${p.hint}`.toLowerCase().includes(query.toLowerCase()));

  const close = () => {
    setOpen(false);
    setQuery("");
  };
  const go = (id: PageId) => {
    navigate(id);
    close();
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return;
      // another popup is up (like agent approval), don't yeet the user away from it
      if (!open && document.querySelector(".modal-backdrop")) return;
      const page = PAGES[Number(e.key) - 1];
      if (e.key.toLowerCase() === "k") setOpen(true);
      else if (page) go(page.id);
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  return (
    <>
      <button type="button" className="btn sm" onClick={() => setOpen(true)}>
        Jump to… <kbd>Ctrl K</kbd>
      </button>
      {open && (
        <Modal title="Jump to" onClose={close} width={480}>
          <input
            className="input"
            autoFocus
            aria-label="Search pages"
            placeholder="Type what you wanna do"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && matches[0] && go(matches[0].id)}
          />
          <div className="switcher-list">
            {matches.map((p) => (
              <button key={p.id} type="button" className="nav-item" onClick={() => go(p.id)}>
                <strong>{p.label}</strong>
                <span className="muted small">{p.hint}</span>
                {PAGES.indexOf(p) < 9 && <kbd>Ctrl {PAGES.indexOf(p) + 1}</kbd>}
              </button>
            ))}
            {matches.length === 0 && <p className="muted small">Nothing matches that. Try another word.</p>}
          </div>
        </Modal>
      )}
    </>
  );
}
