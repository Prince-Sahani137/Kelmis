import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { errorMessage } from "../lib/api";
import { useApp } from "../lib/ctx";

interface Info { id: string; project_id: string; state: string }
const ROWS = 30;
const COLS = 110;

export function TerminalPage() {
  const { activeProject, toast } = useApp();
  const box = useRef<HTMLDivElement>(null);
  const [id, setId] = useState("");
  const projectId = activeProject?.id;
  const fail = (e: unknown) => toast(errorMessage(e), "error");

  // hop back into the shell that's already open, if there is one
  useEffect(() => {
    setId("");
    invoke<Info[]>("terminal_list")
      .then((all) => setId(all.find((t) => t.project_id === projectId && t.state === "running")?.id ?? ""))
      .catch(fail);
  }, [projectId]);

  useEffect(() => {
    if (!id || !box.current) return;
    // shortcut: fixed size, add the xterm fit addon if resizing matters
    const term = new Terminal({ rows: ROWS, cols: COLS, fontFamily: '"Reddit Mono", monospace', fontSize: 13 });
    term.open(box.current);
    term.focus();
    let gone = false;
    const typing = term.onData((data) => invoke("terminal_write", { id, data }).catch(fail));
    const stop = listen<{ session_id: string; data: string }>("terminal-output", ({ payload }) => {
      if (payload.session_id === id) term.write(payload.data);
    });
    stop.then(() => invoke<string>("terminal_history", { id })).then((old) => !gone && term.write(old)).catch(fail);
    return () => {
      gone = true;
      typing.dispose();
      stop.then((off) => off());
      term.dispose();
    };
  }, [id]);

  if (!projectId) return <div className="page muted">Pick a workspace folder first.</div>;

  const open = () => invoke<Info>("terminal_start", { projectId, rows: ROWS, cols: COLS }).then((t) => setId(t.id)).catch(fail);
  const close = () => invoke("terminal_close", { id }).then(() => setId("")).catch(fail);

  return (
    <div className="page">
      <div className="line">
        {id ? <button type="button" className="btn danger" onClick={close}>Close terminal</button>
            : <button type="button" className="btn primary" onClick={open}>Open terminal</button>}
      </div>
      {id && <div ref={box} />}
    </div>
  );
}
