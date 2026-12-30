import {
  Activity,
  Bot,
  Brain,
  Clock,
  Code2,
  GitBranch,
  ListChecks,
  MessageSquare,
  Music2,
  PanelLeft,
  Columns2,
  Plug,
  ScrollText,
  Settings,
  ShieldCheck,
  Sparkles,
  SquareTerminal,
  Stethoscope,
} from "lucide-react";
import { setPanel } from "../lib/panels";
import { useApp, type PageId } from "../lib/ctx";

const NAV: Array<{ id: PageId; label: string; icon: typeof Bot; group: string }> = [
  { id: "chat", label: "Chat", icon: MessageSquare, group: "Assist" },
  { id: "agents", label: "Agents", icon: Bot, group: "Assist" },
  { id: "tasks", label: "Tasks", icon: ListChecks, group: "Assist" },
  { id: "git", label: "Git", icon: GitBranch, group: "Build" },
  { id: "editor", label: "Editor", icon: Code2, group: "Build" },
  { id: "terminal", label: "Terminal", icon: SquareTerminal, group: "Build" },
  { id: "timemachine", label: "Time Machine", icon: Clock, group: "Build" },
  { id: "verify", label: "Verification", icon: ShieldCheck, group: "Build" },
  { id: "mcp", label: "MCP", icon: Plug, group: "Extend" },
  { id: "skills", label: "Skills & Recipes", icon: Sparkles, group: "Extend" },
  { id: "memory", label: "Memory", icon: Brain, group: "Extend" },
  { id: "music", label: "Music", icon: Music2, group: "Extend" },
  { id: "dashboard", label: "Telemetry", icon: Activity, group: "System" },
  { id: "diagnostics", label: "Diagnostics", icon: Stethoscope, group: "System" },
  { id: "audit", label: "Audit & Activity", icon: ScrollText, group: "System" },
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
          <div className="brand-name">KELMIS</div>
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

      <div className="sidebar-foot">
        <div className="sidebar-footer sidebar-workspace">
          {app.activeProject ? (
            <>
              Workspace
              <strong title={app.activeProject.path}>{app.activeProject.name}</strong>
            </>
          ) : (
            "No workspace selected"
          )}
        </div>
        <div className="sidebar-controls">
          <button
            type="button"
            className="btn ghost sm"
            onClick={() => setPanel("rail")}
            title="Collapse sidebar (Ctrl+B)"
            aria-label="Collapse sidebar"
          >
            <PanelLeft size={15} />
          </button>
          <button
            type="button"
            className="btn ghost sm"
            onClick={() => setPanel("nopanel")}
            title="Toggle list panel (Ctrl+Shift+B)"
            aria-label="Toggle list panel"
          >
            <Columns2 size={15} />
          </button>
        </div>
      </div>
    </aside>
  );
}
