import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { SquareTerminal } from "lucide-react";
import { errorMessage } from "../lib/api";
import { useApp } from "../lib/ctx";

interface Info { id: string; project_id: string }
const LAUNCH = [["Shell", ""], ["Claude", "claude"], ["Codex", "codex"], ["OpenCode", "opencode"]];

// one pane = one real PTY. it keeps cooking in the backend even when you leave the page
function Pane({ id, onClose }: { id: string; onClose: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  const [status, setStatus] = useState("idle");
  const { toast } = useApp();

  useEffect(() => {
    const fail = (e: unknown) => toast(errorMessage(e), "error");
    const term = new Terminal({ fontFamily: '"Reddit Mono", "JetBrainsMono Nerd Font", "Symbols Nerd Font", monospace', fontSize: 12 });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(box.current!);
    const resize = new ResizeObserver(() => {
      fit.fit();
      invoke("terminal_resize", { id, rows: term.rows, cols: term.cols }).catch(() => {});
    });
    resize.observe(box.current!);
    const typing = term.onData((data) => invoke("terminal_write", { id, data }).catch(fail));
    let quiet = 0;
    let gone = false;
    const output = listen<{ session_id: string; data: number[] }>("terminal-output", ({ payload }) => {
      if (payload.session_id !== id) return;
      term.write(new Uint8Array(payload.data));
      // vibe check: bytes flowing = working, 2s of silence = idle
      setStatus("working");
      clearTimeout(quiet);
      quiet = window.setTimeout(() => setStatus("idle"), 2000);
    });
    const exit = listen<{ session_id: string }>("terminal-exit", ({ payload }) => payload.session_id === id && setStatus("done"));
    output.then(() => invoke<number[]>("terminal_history", { id })).then((old) => !gone && term.write(new Uint8Array(old))).catch(fail);
    return () => {
      gone = true;
      clearTimeout(quiet);
      resize.disconnect();
      typing.dispose();
      output.then((off) => off());
      exit.then((off) => off());
      term.dispose();
    };
  }, [id]);

  return (
    <section className="pane">
      <header>
        <span className={`dot ${status}`} /> {status}
        <button type="button" className="btn ghost sm" onClick={onClose}>Close</button>
      </header>
      <div className="pane-term" ref={box} />
    </section>
  );
}

export function TerminalPage() {
  const { activeProject, toast } = useApp();
  const [panes, setPanes] = useState<Info[]>([]);
  const projectId = activeProject?.id;
  const fail = (e: unknown) => toast(errorMessage(e), "error");
  const load = () => invoke<Info[]>("terminal_list").then((all) => setPanes(all.filter((t) => t.project_id === projectId))).catch(fail);

  useEffect(() => { load(); }, [projectId]);

  if (!projectId) return <div className="page muted">Pick a workspace folder first.</div>;

  const open = async (command: string) => {
    try {
      await invoke<Info>("terminal_start", { projectId, rows: 24, cols: 80, agent: command });
      await load();
    } catch (e) {
      fail(e);
    }
  };

  return (
    <div className="page panes-page">
      <div className="line">
        {LAUNCH.map(([label, command]) => (
          <button key={label} type="button" className="btn sm" onClick={() => open(command)}>+ {label}</button>
        ))}
      </div>
      {panes.length === 0 ? (
        <div className="empty-state terminal-empty">
          <SquareTerminal size={30} />
          <h3>No terminal panes yet</h3>
          <p>Open a shell or launch an agent above. Panes keep running in the background even when you leave this page.</p>
        </div>
      ) : (
        <div className="panes">
          {panes.map((p) => <Pane key={p.id} id={p.id} onClose={() => invoke("terminal_close", { id: p.id }).then(load).catch(fail)} />)}
        </div>
      )}
    </div>
  );
}
