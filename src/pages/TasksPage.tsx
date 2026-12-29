import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { errorMessage } from "../lib/api";
import { useApp } from "../lib/ctx";

interface Task { id: string; title: string; status: string; assigned_agent: string; last_decision: string }

export function TasksPage() {
  const { activeProject, toast } = useApp();
  const [tasks, setTasks] = useState<Task[]>([]);
  const [title, setTitle] = useState("");
  const [description, setDescription] = useState("");
  const [agent, setAgent] = useState("opencode");
  const projectId = activeProject?.id;

  const fail = (e: unknown) => toast(errorMessage(e), "error");
  const load = () => invoke<Task[]>("task_list", { projectId }).then(setTasks).catch(fail);
  const run = (command: string, args: Record<string, unknown>) => invoke(command, args).then(load).catch(fail);

  useEffect(() => {
    if (!projectId) return;
    // the tick starts approved tasks and closes finished ones
    const tick = () => invoke("scheduler_tick").then(load).catch(fail);
    tick();
    const timer = setInterval(tick, 3000);
    return () => clearInterval(timer);
  }, [projectId]);

  if (!projectId) return <div className="page muted">Pick a workspace folder first.</div>;

  const add = async () => {
    try {
      const task = await invoke<Task>("task_create", {
        input: { project_id: projectId, title, description, assigned_agent: agent, max_retries: 2 },
      });
      await invoke("task_action", { id: task.id, action: "queue" });
      setTitle("");
      setDescription("");
      await load();
    } catch (e) {
      fail(e);
    }
  };

  return (
    <div className="page">
      <div className="card stack">
        <input className="input" aria-label="Task title" placeholder="What should get done?" value={title} onChange={(e) => setTitle(e.target.value)} />
        <textarea className="textarea" aria-label="Task details" placeholder="Details for the agent (optional)" value={description} onChange={(e) => setDescription(e.target.value)} />
        <div className="line">
          <select className="input" aria-label="Agent" value={agent} onChange={(e) => setAgent(e.target.value)}>
            <option value="opencode">OpenCode</option>
            <option value="claude">Claude Code</option>
            <option value="codex">Codex</option>
          </select>
          <button type="button" className="btn primary" disabled={!title.trim()} onClick={add}>Add task</button>
        </div>
      </div>
      {tasks.length === 0 && <p className="muted">No tasks yet. Add one above, you’ll be asked to approve it before it runs.</p>}
      {tasks.map((t) => {
        const action = t.status === "failed" || t.status === "cancelled" ? "retry" : t.status === "draft" ? "queue" : t.status === "completed" ? "" : "cancel";
        return (
          <div key={t.id} className="card line">
            <div className="grow">
              <strong>{t.title}</strong>
              <div className="small muted">{t.status.replace("_", " ")} · {t.assigned_agent} · {t.last_decision}</div>
            </div>
            {action && <button type="button" className="btn sm" onClick={() => run("task_action", { id: t.id, action })}>{action}</button>}
            {t.status !== "running" && <button type="button" className="btn sm danger" onClick={() => run("task_delete", { id: t.id })}>delete</button>}
          </div>
        );
      })}
    </div>
  );
}
