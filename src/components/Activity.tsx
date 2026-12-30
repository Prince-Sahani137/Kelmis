import { useMemo, useState } from "react";
import {
  AlertTriangle,
  Brain,
  ChevronRight,
  FilePenLine,
  FileSearch,
  Info,
  Loader2,
  Plug,
  Terminal,
  Wrench,
} from "lucide-react";
import type { AgentEvent } from "../lib/api";

function isMcp(ev: AgentEvent): boolean {
  if (ev.kind !== "tool") return false;
  const name = ev.title.toLowerCase();
  return name.startsWith("mcp") || name.includes("__") || ev.title.includes(".");
}

function labelFor(ev: AgentEvent): string {
  if (isMcp(ev)) return "MCP tool";
  switch (ev.kind) {
    case "thought":
      return "Thinking";
    case "read":
      return "Read";
    case "write":
      return "Edit";
    case "command":
      return "Command";
    case "tool":
      return "Tool";
    case "error":
      return "Error";
    case "info":
      return "Info";
    default:
      return "Output";
  }
}

function iconFor(ev: AgentEvent) {
  if (isMcp(ev)) return Plug;
  switch (ev.kind) {
    case "thought":
      return Brain;
    case "read":
      return FileSearch;
    case "write":
      return FilePenLine;
    case "command":
      return Terminal;
    case "tool":
      return Wrench;
    case "error":
      return AlertTriangle;
    default:
      return Info;
  }
}

interface Counts {
  commands: number;
  thoughts: number;
  reads: number;
  edits: number;
  tools: number;
  mcp: number;
  errors: number;
}

export function summarizeActivity(events: AgentEvent[]): string {
  const c: Counts = { commands: 0, thoughts: 0, reads: 0, edits: 0, tools: 0, mcp: 0, errors: 0 };
  for (const ev of events) {
    if (ev.kind === "command") c.commands += 1;
    else if (ev.kind === "thought") c.thoughts += 1;
    else if (ev.kind === "read") c.reads += 1;
    else if (ev.kind === "write") c.edits += 1;
    else if (ev.kind === "tool") (isMcp(ev) ? (c.mcp += 1) : (c.tools += 1));
    else if (ev.kind === "error") c.errors += 1;
  }
  const part = (n: number, one: string, many: string) => (n > 0 ? `${n} ${n === 1 ? one : many}` : null);
  return [
    part(c.commands, "command", "commands"),
    part(c.thoughts, "thought", "thoughts"),
    part(c.reads, "read", "reads"),
    part(c.edits, "edit", "edits"),
    part(c.tools, "tool", "tools"),
    part(c.mcp, "MCP tool", "MCP tools"),
    part(c.errors, "error", "errors"),
  ]
    .filter(Boolean)
    .join(", ");
}

export function Activity({ events, live = false }: { events: AgentEvent[]; live?: boolean }) {
  const [open, setOpen] = useState(false);
  const summary = useMemo(() => summarizeActivity(events), [events]);
  if (events.length === 0) return null;

  return (
    <div className="activity">
      <button
        type="button"
        className="activity-summary"
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        title={open ? "Collapse activity" : "Expand activity"}
      >
        <ChevronRight size={13} className={`activity-chevron ${open ? "open" : ""}`} />
        <span className="activity-plus">+</span>
        <span className="activity-counts">{open ? "Hide activity" : summary}</span>
        {live && <Loader2 size={12} className="spin activity-spin" />}
      </button>
      {open && (
        <div className="activity-list">
          {events.map((ev, i) => {
            const Icon = iconFor(ev);
            const label = labelFor(ev);
            const showTitle = ev.title && ev.title.toLowerCase() !== label.toLowerCase();
            return (
              <div key={i} className={`act-row ${ev.kind} ${isMcp(ev) ? "mcp" : ""}`}>
                <span className="act-icon">
                  <Icon size={13} />
                </span>
                <div className="act-body">
                  <div className="act-head">
                    <span className="act-label">{label}</span>
                    {showTitle && <span className="act-title">{ev.title}</span>}
                  </div>
                  {ev.text && <div className="act-text">{ev.text}</div>}
                  {ev.detail && <pre className="act-detail">{ev.detail}</pre>}
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
