import {
  Bot,
  Brain,
  Code2,
  GitBranch,
  ListChecks,
  SquareTerminal,
  MessageSquare,
  Music2,
  Plug,
  Settings,
} from "lucide-react";
import { useApp, type PageId } from "../lib/ctx";

const NAV: Array<{ id: PageId; label: string; icon: typeof Bot; group: string }> = [
  { id: "chat", label: "Chat", icon: MessageSquare, group: "Workspace" },
  { id: "agents", label: "Agents", icon: Bot, group: "Workspace" },
  { id: "git", label: "Git", icon: GitBranch, group: "Workspace" },
  { id: "editor", label: "Editor", icon: Code2, group: "Workspace" },
  { id: "tasks", label: "Tasks", icon: ListChecks, group: "Workspace" },
  { id: "terminal", label: "Agent panes", icon: SquareTerminal, group: "Workspace" },
  { id: "mcp", label: "MCP", icon: Plug, group: "Intelligence" },
  { id: "memory", label: "Memory", icon: Brain, group: "Intelligence" },
  { id: "music", label: "Music", icon: Music2, group: "System" },
  { id: "settings", label: "Settings", icon: Settings, group: "System" },
];

interface SidebarProps {
  page: PageId;
  onNavigate: (page: PageId) => void;
}

export function Sidebar({ page, onNavigate }: SidebarProps) {
  const app = useApp();
  let lastGroup = "";

  return (
    <aside className="sidebar">
      <div className="brand">
        <img className="brand-mark" src="/logo.svg" alt="" />
        <div>
          <div className="brand-name">NIVORA</div>
          <div className="brand-sub">dev studio</div>
        </div>
      </div>

      {NAV.map((item) => {
        const Icon = item.icon;
        const showLabel = item.group !== lastGroup;
        lastGroup = item.group;
        let badge: string | number | null = null;
        if (item.id === "memory") badge = app.memoriesCount > 0 ? app.memoriesCount : null;
        if (item.id === "music") badge = app.music.tracks.length > 0 ? app.music.tracks.length : null;
        return (
          <div key={item.id} style={{ display: "contents" }}>
            {showLabel && <div className="nav-section-label">{item.group}</div>}
            <button
              type="button"
              className={`nav-item ${page === item.id ? "active" : ""}`}
              onClick={() => onNavigate(item.id)}
              title={item.label}
            >
              <Icon size={16} />
              <span>{item.label}</span>
              {badge !== null && <span className="nav-badge">{badge}</span>}
            </button>
          </div>
        );
      })}

      <div className="sidebar-footer">
        {app.activeProject ? (
          <>
            Workspace
            <strong title={app.activeProject.path}>{app.activeProject.name}</strong>
          </>
        ) : (
          "No workspace selected"
        )}
      </div>
    </aside>
  );
}
