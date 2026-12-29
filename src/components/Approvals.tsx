import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { errorMessage } from "../lib/api";
import { useApp } from "../lib/ctx";
import { Modal } from "./Modal";

interface Approval { id: string; action: string; explanation: string; cwd: string; target_paths: string[]; params: Record<string, unknown> }

// pops up anywhere in the app when something is waiting on your yes/no
export function Approvals() {
  const { toast } = useApp();
  const [pending, setPending] = useState<Approval[]>([]);
  const [later, setLater] = useState<string[]>([]);
  const load = () => invoke<Approval[]>("list_approvals").then(setPending).catch(() => {});

  useEffect(() => {
    load();
    const timer = setInterval(load, 3000);
    return () => clearInterval(timer);
  }, []);

  const next = pending.find((a) => !later.includes(a.id));
  if (!next) return null;

  const decide = (approve: boolean) =>
    invoke("decide_approval", { id: next.id, approve, note: "" }).then(load).catch((e) => toast(errorMessage(e), "error"));

  return (
    <Modal
      title="Needs your OK"
      onClose={() => setLater([...later, next.id])}
      footer={
        <>
          <button type="button" className="btn danger" onClick={() => decide(false)}>Deny</button>
          <button type="button" className="btn primary" onClick={() => decide(true)}>Approve once</button>
        </>
      }
    >
      <p>{next.explanation || next.action}</p>
      {/* show the real details, no blind approving */}
      <pre className="tool-result">{JSON.stringify({ action: next.action, ...next.params, folder: next.cwd, files: next.target_paths }, null, 2)}</pre>
    </Modal>
  );
}
