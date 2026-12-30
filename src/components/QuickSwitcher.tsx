import { Fragment, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Loader2, Search } from "lucide-react";
import { api, errorMessage, type Memory, type TextMatch } from "../lib/api";
import { useApp, type PageId } from "../lib/ctx";
import { setPanel } from "../lib/panels";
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

type ResultKind = "page" | "action" | "file" | "content" | "memory";

interface Result {
  id: string;
  kind: ResultKind;
  title: string;
  hint: string;
  run: () => void;
}

const KIND_LABEL: Record<ResultKind, string> = {
  page: "Pages",
  action: "Commands",
  file: "Files",
  content: "Content matches",
  memory: "Memories",
};

/** Returns a score (higher = better) for a subsequence match, or null when it doesn't match. */
function fuzzyScore(text: string, q: string): number | null {
  if (!q) return 0;
  const t = text.toLowerCase();
  const idx = t.indexOf(q);
  if (idx !== -1) return 1000 - idx;
  let pos = 0;
  let score = 0;
  let streak = 0;
  for (const ch of q) {
    const found = t.indexOf(ch, pos);
    if (found === -1) return null;
    streak = found === pos && found > 0 ? streak + 1 : 0;
    score += 1 + streak * 2 + (found === pos ? 2 : 0);
    pos = found + 1;
  }
  return score;
}

function rank<T>(items: T[], text: (item: T) => string, q: string): T[] {
  if (!q) return items;
  return items
    .map((item, index) => ({ item, index, score: fuzzyScore(text(item), q) }))
    .filter((entry): entry is { item: T; index: number; score: number } => entry.score !== null)
    .sort((a, b) => b.score - a.score || a.index - b.index)
    .map((entry) => entry.item);
}

function Highlight({ text, query }: { text: string; query: string }) {
  const q = query.replace(/^>/, "").trim().toLowerCase();
  if (!q) return <>{text}</>;
  const lower = text.toLowerCase();
  const idx = lower.indexOf(q);
  if (idx !== -1) {
    return (
      <>
        {text.slice(0, idx)}
        <mark className="search-mark">{text.slice(idx, idx + q.length)}</mark>
        {text.slice(idx + q.length)}
      </>
    );
  }
  // Fuzzy hit: mark the subsequence characters that matched, keeping the original casing.
  const marks = new Set<number>();
  let pos = 0;
  for (const ch of q) {
    const found = lower.indexOf(ch, pos);
    if (found === -1) return <>{text}</>;
    marks.add(found);
    pos = found + 1;
  }
  const parts = [];
  let i = 0;
  let key = 0;
  while (i < text.length) {
    const marked = marks.has(i);
    let j = i + 1;
    while (j < text.length && marks.has(j) === marked) j++;
    parts.push(
      marked ? (
        <mark key={key++} className="search-mark">{text.slice(i, j)}</mark>
      ) : (
        <Fragment key={key++}>{text.slice(i, j)}</Fragment>
      ),
    );
    i = j;
  }
  return <>{parts}</>;
}

export function QuickSwitcher() {
  const { navigate, activeProject, toast } = useApp();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [contentMode, setContentMode] = useState(false);
  const [selected, setSelected] = useState(0);
  const [files, setFiles] = useState<string[]>([]);
  const [memories, setMemories] = useState<Memory[]>([]);
  const [contentMatches, setContentMatches] = useState<TextMatch[]>([]);
  const [contentLoading, setContentLoading] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  const close = useCallback(() => {
    setOpen(false);
    setQuery("");
    setContentMode(false);
    setSelected(0);
  }, []);

  const go = useCallback(
    (page: PageId) => {
      navigate(page);
      close();
    },
    [navigate, close],
  );

  const openInEditor = useCallback(
    (path: string) => {
      sessionStorage.setItem("kelmis.pendingFile", path);
      window.dispatchEvent(new CustomEvent("kelmis:open-file", { detail: path }));
      navigate("editor");
      close();
    },
    [navigate, close],
  );

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey;
      if (!mod || e.altKey) return;
      const key = e.key.toLowerCase();
      const contentShortcut = e.shiftKey && key === "f";
      if (key === "k" || key === "p" || contentShortcut) {
        // another popup is up (like agent approval), don't yeet the user away from it
        if (!open && document.querySelector(".modal-backdrop")) return;
        e.preventDefault();
        if (contentShortcut) {
          if (open && contentMode) {
            setOpen(false);
            setQuery("");
            return;
          }
          setContentMode(true);
          setQuery("");
          setOpen(true);
        } else {
          if (open && !contentMode) {
            setOpen(false);
            setQuery("");
            return;
          }
          setContentMode(false);
          setQuery("");
          setOpen(true);
        }
        return;
      }
      if (!e.shiftKey) {
        if (!open && document.querySelector(".modal-backdrop")) return;
        const page = PAGES[Number(e.key) - 1];
        if (page) {
          e.preventDefault();
          go(page.id);
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, contentMode, go]);

  // Load workspace files whenever the palette opens (not on every keystroke).
  useEffect(() => {
    if (!open) return;
    if (!activeProject) {
      setFiles([]);
      return;
    }
    let cancelled = false;
    api
      .listWorkspaceFiles(activeProject.id)
      .then((list) => {
        if (!cancelled) setFiles(list);
      })
      .catch(() => {
        if (!cancelled) setFiles([]);
      });
    return () => {
      cancelled = true;
    };
  }, [open, activeProject]);

  // Content grep or memory search, whichever mode is active.
  useEffect(() => {
    if (!open) return;
    const q = query.trim();
    if (contentMode) {
      setMemories([]);
      if (!activeProject || q.length < 2) {
        setContentMatches([]);
        setContentLoading(false);
        return;
      }
      let cancelled = false;
      setContentLoading(true);
      const timer = window.setTimeout(() => {
        api
          .searchWorkspaceText(activeProject.id, q, 40)
          .then((list) => {
            if (!cancelled) {
              setContentMatches(list);
              setContentLoading(false);
            }
          })
          .catch((e) => {
            if (!cancelled) {
              setContentMatches([]);
              setContentLoading(false);
              toast(errorMessage(e), "error");
            }
          });
      }, 180);
      return () => {
        cancelled = true;
        window.clearTimeout(timer);
      };
    }
    setContentMatches([]);
    setContentLoading(false);
    if (q.length < 2 || q.startsWith(">")) {
      setMemories([]);
      return;
    }
    let cancelled = false;
    const timer = window.setTimeout(() => {
      api
        .searchMemories(q)
        .then((list) => {
          if (!cancelled) setMemories(list.slice(0, 5));
        })
        .catch((e) => {
          if (!cancelled) {
            setMemories([]);
            toast(errorMessage(e), "error");
          }
        });
    }, 160);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [open, query, contentMode, activeProject, toast]);

  const results = useMemo<Result[]>(() => {
    if (contentMode) {
      return contentMatches.map((m) => ({
        id: `content:${m.path}:${m.line}:${m.text}`,
        kind: "content",
        title: `${m.path}:${m.line}`,
        hint: m.text,
        run: () => openInEditor(m.path),
      }));
    }
    const raw = query.trim();
    const commandsOnly = raw.startsWith(">");
    const q = (commandsOnly ? raw.slice(1) : raw).trim().toLowerCase();

    const pageResults: Result[] = rank(
      PAGES,
      (p) => `${p.label} ${p.hint}`,
      q,
    ).map((p) => ({
      id: `page:${p.id}`,
      kind: "page",
      title: p.label,
      hint: p.hint,
      run: () => go(p.id),
    }));

    const actions: Result[] = [
      { id: "action:rail", kind: "action", title: "Toggle sidebar", hint: "Collapse or show the left navigation rail", run: () => { setPanel("rail"); close(); } },
      { id: "action:nopanel", kind: "action", title: "Toggle list panel", hint: "Hide or show the secondary list column", run: () => { setPanel("nopanel"); close(); } },
    ];
    const actionResults = rank(actions, (a) => `${a.title} ${a.hint}`, q);

    if (commandsOnly) return [...pageResults, ...actionResults];

    const fileResults: Result[] = q
      ? rank(files, (f) => f, q)
          .slice(0, 8)
          .map((f) => ({
            id: `file:${f}`,
            kind: "file",
            title: f,
            hint: "Open in editor",
            run: () => openInEditor(f),
          }))
      : [];

    const memoryResults: Result[] = memories.map((m) => ({
      id: `memory:${m.id}`,
      kind: "memory",
      title: m.text,
      hint: m.category || "Memory",
      run: () => go("memory"),
    }));

    // Commands are the main thing when the query matches a page name; files only add on top.
    return [
      ...pageResults.slice(0, raw ? 6 : 16),
      ...actionResults.slice(0, raw ? 3 : 2),
      ...fileResults,
      ...memoryResults,
    ];
  }, [query, contentMode, contentMatches, files, memories, openInEditor, go, close]);

  useEffect(() => {
    setSelected(0);
  }, [query, contentMode, open]);

  const active = Math.min(selected, Math.max(0, results.length - 1));

  const runResult = (r: Result | undefined) => {
    if (r) r.run();
  };

  const renderResults = () => {
    let lastKind: ResultKind | null = null;
    return results.map((r, i) => {
      const showGroup = r.kind !== lastKind;
      lastKind = r.kind;
      return (
        <Fragment key={r.id}>
          {showGroup && <div className="search-group">{KIND_LABEL[r.kind]}</div>}
          <button
            type="button"
            className={`nav-item search-result search-result-${r.kind} ${i === active ? "active" : ""}`}
            onMouseEnter={() => setSelected(i)}
            onClick={() => runResult(r)}
          >
            <span className="search-result-title truncate">
              <Highlight text={r.title} query={query} />
            </span>
            <span className="small muted truncate search-result-hint">
              <Highlight text={r.hint} query={query} />
            </span>
          </button>
        </Fragment>
      );
    });
  };

  const emptyText = contentMode
    ? !activeProject
      ? "Select a workspace to search file contents."
      : query.trim().length < 2
        ? "Type at least 2 characters to grep your workspace files."
        : contentLoading
          ? "Searching…"
          : "No matches in file contents."
    : "Nothing matches that. Try another word.";

  return (
    <>
      <button
        type="button"
        className="search-trigger"
        onClick={() => {
          setContentMode(false);
          setQuery("");
          setOpen(true);
        }}
        title="Search pages, files and memories (Ctrl+K) · search inside files (Ctrl+Shift+F)"
      >
        <Search size={14} />
        <span className="search-trigger-text">Search or jump to…</span>
        <kbd>Ctrl K</kbd>
      </button>
      {open && (
        <Modal title="Search" onClose={close} width={680}>
          <div className="search-input-wrap">
            <Search size={16} />
            <input
              ref={inputRef}
              className="search-input"
              autoFocus
              aria-label={contentMode ? "Search inside workspace files" : "Search pages, files and memories"}
              placeholder={
                contentMode
                  ? "Search inside workspace files…"
                  : "Search pages, files, memories… (use > for commands)"
              }
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "ArrowDown") {
                  e.preventDefault();
                  setSelected((i) => Math.min(results.length - 1, i + 1));
                } else if (e.key === "ArrowUp") {
                  e.preventDefault();
                  setSelected((i) => Math.max(0, i - 1));
                } else if (e.key === "Enter") {
                  e.preventDefault();
                  runResult(results[active] ?? results[0]);
                }
              }}
            />
            <kbd>Esc</kbd>
          </div>
          <div className="search-modes">
            <button
              type="button"
              className={`chip ${!contentMode ? "active" : ""}`}
              onClick={() => {
                setContentMode(false);
                setSelected(0);
                inputRef.current?.focus();
              }}
            >
              Commands &amp; files
            </button>
            <button
              type="button"
              className={`chip ${contentMode ? "active" : ""}`}
              onClick={() => {
                setContentMode(true);
                setSelected(0);
                inputRef.current?.focus();
              }}
            >
              Search in files
            </button>
            {contentLoading && <Loader2 size={13} className="spin muted" />}
          </div>
          <div className="switcher-list search-results">
            {results.length > 0
              ? renderResults()
              : !contentLoading && (
                  <p className="muted small" style={{ padding: "10px 6px" }}>
                    {emptyText}
                  </p>
                )}
          </div>
          <div className="search-footer">
            <span><kbd>↑</kbd> <kbd>↓</kbd> navigate</span>
            <span><kbd>Enter</kbd> open</span>
            <span><kbd>Esc</kbd> close</span>
            <span className="grow" />
            <span><kbd>Ctrl+Shift+F</kbd> search in files</span>
          </div>
        </Modal>
      )}
    </>
  );
}
