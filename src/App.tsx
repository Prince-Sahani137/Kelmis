import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle, CheckCircle2, Info, Loader2, X } from "lucide-react";
import { api, errorMessage, type Bootstrap, type MusicState, type Project, type ProviderInfo } from "./lib/api";
import { AppCtx, type AppShared, type ConfirmOptions, type PageId, type ToastKind } from "./lib/ctx";
import { Approvals } from "./components/Approvals";
import { Modal } from "./components/Modal";
import { TasksPage } from "./pages/TasksPage";
import { TerminalPage } from "./pages/TerminalPage";
import { Sidebar } from "./components/Sidebar";
import { MiniPlayer } from "./components/MiniPlayer";
import { TopBar } from "./components/TopBar";
import { ChatPage } from "./pages/ChatPage";
import { AgentsPage } from "./pages/AgentsPage";
import { GitPage } from "./pages/GitPage";
import { EditorPage } from "./pages/EditorPage";
import { McpPage } from "./pages/McpPage";
import { MemoryPage } from "./pages/MemoryPage";
import { MusicPage } from "./pages/MusicPage";
import { SettingsPage } from "./pages/SettingsPage";
import { VerifyPage } from "./pages/VerifyPage";
import { TimeMachinePage } from "./pages/TimeMachinePage";
import { SkillsPage } from "./pages/SkillsPage";
import { DashboardPage } from "./pages/DashboardPage";
import { DiagnosticsPage } from "./pages/DiagnosticsPage";
import { AuditPage } from "./pages/AuditPage";

interface Toast {
  id: number;
  message: string;
  kind: ToastKind;
}

interface ConfirmState {
  title: string;
  message: string;
  confirmLabel: string;
  danger: boolean;
  resolve: (confirmed: boolean) => void;
}

const EMPTY_MUSIC: MusicState = {
  tracks: [],
  current_index: -1,
  playing: false,
  paused: false,
  volume: 80,
  backend: "",
  current: null,
};

const PAGES: PageId[] = ["chat", "agents", "tasks", "git", "editor", "terminal", "mcp", "skills", "timemachine", "verify", "dashboard", "diagnostics", "audit", "memory", "music", "settings"];

function initialPage(): PageId {
  const hash = window.location.hash.replace(/^#\/?/, "");
  return (PAGES as string[]).includes(hash) ? (hash as PageId) : "chat";
}

export default function App() {
  const [page, setPage] = useState<PageId>(initialPage);
  const [projects, setProjects] = useState<Project[]>([]);
  const [activeProjectId, setActiveProjectId] = useState<string | null>(null);
  const [providers, setProviders] = useState<ProviderInfo[]>([]);
  const [defaultProvider, setDefaultProvider] = useState("");
  const [defaultModel, setDefaultModelState] = useState("");
  const [music, setMusic] = useState<MusicState>(EMPTY_MUSIC);
  const [memoriesCount, setMemoriesCount] = useState(0);
  const [ready, setReady] = useState(false);
  const [bootError, setBootError] = useState<string | null>(null);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [confirmState, setConfirmState] = useState<ConfirmState | null>(null);
  const toastSeq = useRef(0);
  const musicRef = useRef<MusicState>(EMPTY_MUSIC);
  musicRef.current = music;

  const toast = useCallback((message: string, kind: ToastKind = "info") => {
    const id = ++toastSeq.current;
    setToasts((prev) => [...prev.slice(-3), { id, message, kind }]);
    window.setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, kind === "error" ? 7000 : 4000);
  }, []);

  // In-app confirmation. Native window.confirm() blocks/returns inconsistently in WebKitGTK
  // (the action can run before the dialog is answered), so we never use it for destructive steps.
  const confirm = useCallback((options: string | ConfirmOptions) => {
    const opts = typeof options === "string" ? { message: options } : options;
    return new Promise<boolean>((resolve) => {
      setConfirmState({
        title: opts.title ?? "Please confirm",
        message: opts.message,
        confirmLabel: opts.confirmLabel ?? "Confirm",
        danger: opts.danger ?? false,
        resolve,
      });
    });
  }, []);

  const answerConfirm = useCallback((confirmed: boolean) => {
    setConfirmState((cur) => {
      cur?.resolve(confirmed);
      return null;
    });
  }, []);

  const applyBootstrap = useCallback((b: Bootstrap) => {
    setProjects(b.projects);
    setActiveProjectId(b.active_project);
    setProviders(b.providers);
    setDefaultProvider(b.default_provider);
    setDefaultModelState(b.default_model);
    setMusic(b.music);
    setMemoriesCount(b.memories_count);
  }, []);

  const refreshBootstrap = useCallback(async () => {
    try {
      applyBootstrap(await api.bootstrap());
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  }, [applyBootstrap, toast]);

  const refreshProviders = useCallback(async () => {
    try {
      setProviders(await api.listProviders());
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  }, [toast]);

  const refreshMemoriesCount = useCallback(async () => {
    try {
      setMemoriesCount((await api.listMemories()).length);
    } catch {
      // non-critical badge
    }
  }, []);

  const setDefaultModel = useCallback(
    async (providerId: string, model: string) => {
      await api.setDefaultModel(providerId, model);
      setDefaultProvider(providerId);
      setDefaultModelState(model);
    },
    [],
  );

  const navigate = useCallback((next: PageId) => {
    setPage(next);
    window.location.hash = `#/${next}`;
  }, []);

  // Initial bootstrap.
  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const b = await api.bootstrap();
        if (cancelled) return;
        applyBootstrap(b);
        setReady(true);
        // pull opencode's model list in the background, no big deal if it isn't installed
        api.fetchModels("opencode").then(refreshProviders).catch(() => {});
      } catch (e) {
        if (!cancelled) setBootError(errorMessage(e));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [applyBootstrap]);

  // Keep the page in sync with the URL hash (back/forward).
  useEffect(() => {
    const onHash = () => setPage(initialPage());
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, []);

  // Poll music every 1.5s. No websocket for this: the mpv child process can't push events to us,
  // so polling is how auto-advance, track-end and volume changes reach the UI.
  useEffect(() => {
    if (!ready) return;
    let stopped = false;
    const tick = async () => {
      try {
        const next = await api.musicPoll();
        if (stopped) return;
        const prev = musicRef.current;
        const changed =
          prev.playing !== next.playing ||
          prev.paused !== next.paused ||
          prev.volume !== next.volume ||
          prev.backend !== next.backend ||
          prev.tracks.length !== next.tracks.length ||
          prev.current?.path !== next.current?.path;
        if (changed) setMusic(next);
      } catch {
        // transient poll errors are whatever, next tick will try again
      }
    };
    const timer = window.setInterval(() => void tick(), 1500);
    return () => {
      stopped = true;
      window.clearInterval(timer);
    };
  }, [ready]);

  const activeProject = useMemo(
    () => projects.find((p) => p.id === activeProjectId) ?? null,
    [projects, activeProjectId],
  );

  const shared: AppShared = useMemo(
    () => ({
      projects,
      activeProject,
      providers,
      defaultProvider,
      defaultModel,
      music,
      setMusic,
      memoriesCount,
      refreshMemoriesCount,
      refreshBootstrap,
      refreshProviders,
      setDefaultModel,
      toast,
      confirm,
      navigate,
    }),
    [
      projects,
      activeProject,
      providers,
      defaultProvider,
      defaultModel,
      music,
      memoriesCount,
      refreshMemoriesCount,
      refreshBootstrap,
      refreshProviders,
      setDefaultModel,
      toast,
      confirm,
      navigate,
    ],
  );

  if (bootError) {
    return (
      <div className="boot-screen">
        <div className="card" style={{ maxWidth: 520, textAlign: "center", padding: 28 }}>
          <AlertTriangle size={32} style={{ color: "var(--danger)" }} />
          <h2 style={{ margin: "12px 0 6px" }}>Kelmis could not start</h2>
          <p className="small muted" style={{ margin: 0 }}>{bootError}</p>
          <button type="button" className="btn primary" style={{ marginTop: 16 }} onClick={() => window.location.reload()}>
            Retry
          </button>
        </div>
      </div>
    );
  }

  if (!ready) {
    return (
      <div className="boot-screen">
        <div className="brand-mark" style={{ width: 54, height: 54, fontSize: 26, borderRadius: 16 }}>K</div>
        <div className="row small muted" style={{ marginTop: 14 }}>
          <Loader2 size={14} className="spin" /> Starting Kelmis…
        </div>
      </div>
    );
  }

  return (
    <AppCtx.Provider value={shared}>
      <div className="app-shell">
        <Sidebar page={page} onNavigate={navigate} />
        <div className="main-area">
          <TopBar page={page} />
          {page === "chat" && <ChatPage />}
          {page === "agents" && <AgentsPage />}
          {page === "git" && <GitPage />}
          {page === "editor" && <EditorPage />}
          {page === "mcp" && <McpPage />}
          {page === "memory" && <MemoryPage />}
          {page === "music" && <MusicPage />}
          {page === "settings" && <SettingsPage />}
          {page === "tasks" && <TasksPage />}
          {page === "terminal" && <TerminalPage />}
          {page === "verify" && <VerifyPage />}
          {page === "timemachine" && <TimeMachinePage />}
          {page === "skills" && <SkillsPage />}
          {page === "dashboard" && <DashboardPage />}
          {page === "diagnostics" && <DiagnosticsPage />}
          {page === "audit" && <AuditPage />}
          <footer className="playerbar"><MiniPlayer /></footer>
          <Approvals />
          {confirmState && (
            <Modal
              title={confirmState.title}
              onClose={() => answerConfirm(false)}
              width={480}
              footer={
                <>
                  <button type="button" className="btn" onClick={() => answerConfirm(false)}>Cancel</button>
                  <button
                    type="button"
                    className={`btn ${confirmState.danger ? "danger" : "primary"}`}
                    onClick={() => answerConfirm(true)}
                  >
                    {confirmState.confirmLabel}
                  </button>
                </>
              }
            >
              <p className="small" style={{ whiteSpace: "pre-wrap", margin: 0 }}>{confirmState.message}</p>
            </Modal>
          )}
        </div>
      </div>

      {toasts.length > 0 && (
        <div className="toast-stack">
          {toasts.map((t) => (
            <div key={t.id} className={`toast ${t.kind}`}>
              {t.kind === "error" ? (
                <AlertTriangle size={15} />
              ) : t.kind === "success" ? (
                <CheckCircle2 size={15} />
              ) : (
                <Info size={15} />
              )}
              <span className="grow">{t.message}</span>
              <button
                type="button"
                className="btn ghost icon sm"
                onClick={() => setToasts((prev) => prev.filter((x) => x.id !== t.id))}
                aria-label="Dismiss"
              >
                <X size={13} />
              </button>
            </div>
          ))}
        </div>
      )}
    </AppCtx.Provider>
  );
}
