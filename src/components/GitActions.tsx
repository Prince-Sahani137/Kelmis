import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { Archive, ChevronDown, Loader2, Sparkles, Square } from "lucide-react";
import {
  api,
  errorMessage,
  newRequestId,
  type AiDelta,
  type AiDone,
  type AiError,
} from "../lib/api";
import { useApp } from "../lib/ctx";
import { useModelSelection } from "../lib/useModelSelection";

interface Props {
  projectId: string;
  branch: string;
  changed: string[];
  staged: string[];
  merging: boolean;
  conflicts: string[];
  stashCount: number;
  onDone: () => Promise<void>;
}

function cleanCommitMessage(raw: string): string {
  return raw
    .replace(/^```[a-z]*\s*/i, "")
    .replace(/```$/i, "")
    .trim()
    .replace(/^["'`]|["'`]$/g, "")
    .split("\n")[0]
    .trim();
}

export function GitActions({ projectId, branch, changed, staged, merging, conflicts, stashCount, onDone }: Props) {
  const app = useApp();
  const [branches, setBranches] = useState<string[]>([]);
  const [newBranch, setNewBranch] = useState("");
  const [mergeBranch, setMergeBranch] = useState("");
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  const [generating, setGenerating] = useState<string | null>(null);
  const genRef = useRef<string | null>(null);
  const [selection] = useModelSelection(app.providers, app.defaultProvider, app.defaultModel, "kelmis.commit.model");

  useEffect(() => {
    api.gitBranches(projectId).then(setBranches).catch((e) => app.toast(errorMessage(e), "error"));
  }, [projectId, branch, busy, app.toast]);

  // Stream the AI commit message into the textarea.
  useEffect(() => {
    const offs: Array<() => void> = [];
    let dead = false;
    const keep = (off: () => void) => (dead ? off() : void offs.push(off));
    (async () => {
      keep(
        await listen<AiDelta>("ai-delta", (ev) => {
          if (ev.payload.channel !== "commit" || ev.payload.request_id !== genRef.current) return;
          setMessage((prev) => prev + ev.payload.delta);
        }),
      );
      keep(
        await listen<AiDone>("ai-done", (ev) => {
          if (ev.payload.channel !== "commit" || ev.payload.request_id !== genRef.current) return;
          genRef.current = null;
          setGenerating(null);
          setMessage(cleanCommitMessage(ev.payload.content));
        }),
      );
      keep(
        await listen<AiError>("ai-error", (ev) => {
          if (ev.payload.channel !== "commit" || ev.payload.request_id !== genRef.current) return;
          genRef.current = null;
          setGenerating(null);
          app.toast(ev.payload.error, "error");
        }),
      );
    })();
    return () => {
      offs.forEach((off) => off());
      dead = true;
    };
  }, [app.toast]);

  const run = async (action: "commit" | "commit_push" | "pull" | "switch" | "create", arg = "") => {
    setBusy(true);
    try {
      const output = await api.gitAction(projectId, action, arg);
      app.toast(output || (action === "pull" ? "Pulled." : "Done."), "success");
      if (action === "commit" || action === "commit_push") setMessage("");
      if (action === "create") setNewBranch("");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      // Refresh even on failure: the commit may exist although the push did not.
      await onDone();
      setBusy(false);
    }
  };

  const commit = async () => run("commit", message);

  const commitAndPush = async () => {
    const files = staged.length > 0 ? staged : changed;
    const scope = staged.length > 0 ? `${staged.length} staged file${staged.length === 1 ? "" : "s"}` : `all ${changed.length} changed files`;
    const leftover =
      staged.length > 0 && changed.length > staged.length
        ? `\n\n${changed.length - staged.length} unstaged file(s) will stay in your working tree.`
        : "";
    const ok = await app.confirm({
      title: changed.length ? "Commit and push" : "Push",
      message: changed.length
        ? `Commit ${scope} on ${branch} and push?\n\n${files.slice(0, 20).join("\n")}${files.length > 20 ? `\n…and ${files.length - 20} more` : ""}${leftover}`
        : `Push ${branch} to the remote?`,
      confirmLabel: changed.length ? "Commit & push" : "Push",
    });
    if (ok) await run("commit_push", message);
  };

  const generateMessage = async () => {
    if (!selection.providerId || !selection.model) {
      app.toast("Add an AI provider in Settings first.", "error");
      return;
    }
    const requestId = newRequestId();
    genRef.current = requestId;
    setGenerating(requestId);
    setMessage("");
    try {
      const context = await api.gitReviewContext(projectId, "WORKING", null, null);
      await api.aiComplete({
        request_id: requestId,
        channel: "commit",
        provider_id: selection.providerId,
        model: selection.model,
        system:
          "You write concise git commit messages in imperative mood. Reply with only the commit message on one line, at most 72 characters. No quotes, no markdown, no explanation.",
        prompt: `${context}\n\nWrite a commit message for these changes.`,
      });
    } catch (e) {
      genRef.current = null;
      setGenerating(null);
      app.toast(errorMessage(e), "error");
    }
  };

  const stopGenerate = async () => {
    if (!generating) return;
    try {
      await api.stopGeneration(generating);
    } catch {
      // generation already finished
    }
    genRef.current = null;
    setGenerating(null);
  };

  const merge = async () => {
    if (!mergeBranch) return;
    setBusy(true);
    try {
      const out = await api.gitMerge(projectId, mergeBranch);
      app.toast(out, "success");
      setMergeBranch("");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      await onDone();
      setBusy(false);
    }
  };

  const continueMerge = async () => {
    setBusy(true);
    try {
      app.toast(await api.gitMergeContinue(projectId), "success");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      await onDone();
      setBusy(false);
    }
  };

  const abortMerge = async () => {
    const ok = await app.confirm({
      title: "Abort merge?",
      message: "The in-progress merge and any conflict resolutions will be discarded.",
      confirmLabel: "Abort merge",
      danger: true,
    });
    if (!ok) return;
    setBusy(true);
    try {
      app.toast(await api.gitMergeAbort(projectId), "info");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      await onDone();
      setBusy(false);
    }
  };

  const stash = async (pop: boolean) => {
    if (pop) {
      const ok = await app.confirm({
        title: "Pop stash?",
        message: `Apply the latest stash (${stashCount} saved) to your working tree?`,
        confirmLabel: "Pop stash",
      });
      if (!ok) return;
    }
    setBusy(true);
    try {
      app.toast(pop ? await api.gitStashPop(projectId) : await api.gitStash(projectId), "success");
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      await onDone();
      setBusy(false);
    }
  };

  const otherBranches = branches.filter((b) => b !== branch && !b.startsWith("remotes/"));

  return (
    <div className="git-actions">
      <div className="row">
        <select className="input sm grow" aria-label="Branch" value={branch} disabled={busy} onChange={(e) => void run("switch", e.target.value)}>
          {!branches.includes(branch) && <option value={branch}>{branch}</option>}
          {branches.map((b) => (
            <option key={b} value={b}>{b}</option>
          ))}
        </select>
        <button type="button" className="btn sm" disabled={busy} onClick={() => void run("pull")}>Pull</button>
      </div>

      <div className="git-message">
        <textarea
          className="input sm"
          rows={2}
          placeholder="Commit message"
          value={message}
          onChange={(e) => setMessage(e.target.value)}
          disabled={!!generating}
        />
        {generating ? (
          <button type="button" className="btn sm" onClick={() => void stopGenerate()} title="Stop generating">
            <Square size={11} />
          </button>
        ) : (
          <button
            type="button"
            className="btn sm"
            disabled={busy || changed.length === 0}
            onClick={() => void generateMessage()}
            title="Write the commit message with AI"
          >
            <Sparkles size={12} />
          </button>
        )}
      </div>
      {changed.length > 0 ? (
        <div className="row">
          <button
            type="button"
            className="btn grow"
            disabled={busy || !!generating || !message.trim()}
            onClick={() => void commit()}
            title={staged.length > 0 ? "Commit staged files" : "Stage everything and commit"}
          >
            {staged.length ? `Commit ${staged.length} staged` : "Commit all"}
          </button>
          <button
            type="button"
            className="btn primary grow"
            disabled={busy || !!generating || !message.trim()}
            onClick={() => void commitAndPush()}
          >
            {busy ? "Working…" : "Commit & push"}
          </button>
        </div>
      ) : (
        <button type="button" className="btn primary" disabled={busy} onClick={() => void commitAndPush()}>
          {busy ? "Working…" : "Push"}
        </button>
      )}

      <details className="git-more">
        <summary>
          <ChevronDown size={13} /> Branch, merge & stash
        </summary>
        <div className="git-more-body">
          <div className="row">
            <input
              className="input sm grow"
              placeholder="New branch name"
              value={newBranch}
              onChange={(e) => setNewBranch(e.target.value)}
            />
            <button type="button" className="btn sm" disabled={busy || !newBranch.trim()} onClick={() => void run("create", newBranch)}>
              Create
            </button>
          </div>
          <div className="row">
            <select
              className="input sm grow"
              aria-label="Branch to merge"
              value={mergeBranch}
              disabled={busy || merging}
              onChange={(e) => setMergeBranch(e.target.value)}
            >
              <option value="">Merge a branch…</option>
              {otherBranches.map((b) => (
                <option key={b} value={b}>{b}</option>
              ))}
            </select>
            <button type="button" className="btn sm" disabled={busy || merging || !mergeBranch} onClick={() => void merge()}>
              Merge
            </button>
          </div>
          <div className="row">
            <button type="button" className="btn sm grow" disabled={busy || changed.length === 0 || merging} onClick={() => void stash(false)}>
              <Archive size={12} /> Stash changes
            </button>
            <button type="button" className="btn sm" disabled={busy || stashCount === 0 || merging} onClick={() => void stash(true)}>
              Pop ({stashCount})
            </button>
          </div>
          {merging && (
            <>
              <div className="small muted">
                {conflicts.length > 0
                  ? `${conflicts.length} conflicted file${conflicts.length === 1 ? "" : "s"} — resolve and stage them, then continue.`
                  : "No conflicts left. Continue to finish the merge."}
              </div>
              <div className="row">
                <button type="button" className="btn sm primary grow" disabled={busy || conflicts.length > 0} onClick={() => void continueMerge()}>
                  Continue merge
                </button>
                <button type="button" className="btn sm danger" disabled={busy} onClick={() => void abortMerge()}>
                  Abort
                </button>
              </div>
            </>
          )}
        </div>
      </details>
    </div>
  );
}
