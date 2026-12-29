import { useEffect, useState } from "react";
import { api, errorMessage } from "../lib/api";
import { useApp } from "../lib/ctx";

interface Props {
  projectId: string;
  branch: string;
  changed: string[];
  onDone: () => Promise<void>;
}

export function GitActions({ projectId, branch, changed, onDone }: Props) {
  const app = useApp();
  const [branches, setBranches] = useState<string[]>([]);
  const [newBranch, setNewBranch] = useState("");
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    api.gitBranches(projectId).then(setBranches).catch((e) => app.toast(errorMessage(e), "error"));
  }, [projectId, branch, busy, app.toast]);

  const run = async (action: "commit_push" | "pull" | "switch" | "create", arg = "") => {
    setBusy(true);
    try {
      const output = await api.gitAction(projectId, action, arg);
      app.toast(action === "commit_push" ? output : "Done.", "success");
      if (action === "commit_push") setMessage("");
      if (action === "create") setNewBranch("");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      // Refresh even on failure: the commit may exist although the push did not.
      await onDone();
      setBusy(false);
    }
  };

  const commitAndPush = async () => {
    const ok = await app.confirm({
      title: changed.length ? "Commit and push" : "Push",
      message: changed.length
        ? `Commit all ${changed.length} changed files on ${branch} and push?\n\n${changed.slice(0, 20).join("\n")}${changed.length > 20 ? `\n…and ${changed.length - 20} more` : ""}`
        : `Push ${branch} to the remote?`,
      confirmLabel: changed.length ? "Commit & push" : "Push",
    });
    if (ok) await run("commit_push", message);
  };

  return (
    <div style={{ display: "grid", gap: 8, padding: 10, borderBottom: "1px solid var(--border-soft)" }}>
      <div className="row">
        <select className="input sm grow" aria-label="Branch" value={branch} disabled={busy} onChange={(e) => void run("switch", e.target.value)}>
          {!branches.includes(branch) && <option value={branch}>{branch}</option>}
          {branches.map((b) => (
            <option key={b} value={b}>{b}</option>
          ))}
        </select>
        <button type="button" className="btn sm" disabled={busy} onClick={() => void run("pull")}>Pull</button>
      </div>
      <div className="row">
        <input className="input sm grow" placeholder="New branch name" value={newBranch} onChange={(e) => setNewBranch(e.target.value)} />
        <button type="button" className="btn sm" disabled={busy || !newBranch.trim()} onClick={() => void run("create", newBranch)}>Create</button>
      </div>
      <textarea className="input sm" rows={2} placeholder="Commit message" value={message} onChange={(e) => setMessage(e.target.value)} />
      <button type="button" className="btn primary" disabled={busy || (changed.length > 0 && !message.trim())} onClick={() => void commitAndPush()}>
        {busy ? "Working…" : changed.length ? "Commit & push" : "Push"}
      </button>
    </div>
  );
}
