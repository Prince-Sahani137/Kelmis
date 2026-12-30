import { Check, Minus, Plus, RotateCcw } from "lucide-react";
import type { DiffFile } from "../lib/api";

interface DiffViewProps {
  files: DiffFile[];
  selectedFile: string | null;
  selectedHunk: number | null;
  onSelectFile: (path: string) => void;
  onSelectHunk: (path: string, hunkIndex: number) => void;
  /** When provided, each file gets stage / unstage / discard buttons (working tree diff only). */
  onStage?: (path: string) => void;
  onUnstage?: (path: string) => void;
  onDiscard?: (file: DiffFile) => void;
}

function statusColor(status: string): string {
  switch (status) {
    case "added":
      return "green";
    case "deleted":
      return "red";
    case "renamed":
      return "purple";
    default:
      return "yellow";
  }
}

export function DiffView({ files, selectedFile, selectedHunk, onSelectFile, onSelectHunk, onStage, onUnstage, onDiscard }: DiffViewProps) {
  if (files.length === 0) {
    return (
      <div className="empty-state" style={{ padding: 30 }}>
        <p>No changes to show.</p>
      </div>
    );
  }
  return (
    <div>
      {files.map((file) => {
        const path = file.new_path || file.old_path;
        const isSelected = selectedFile === path;
        return (
          <div className="diff-file" key={`${file.old_path}->${file.new_path}`}>
            <div
              className={`diff-file-head ${isSelected ? "selected" : ""}`}
              onClick={() => onSelectFile(path)}
              title="Select this file as AI context"
            >
              <span className={`badge ${statusColor(file.status)}`}>{file.status}</span>
              <span className="diff-file-path grow">
                {file.old_path && file.old_path !== file.new_path ? `${file.old_path} → ${file.new_path}` : path}
              </span>
              {onStage && onUnstage && onDiscard && (
                <span className="diff-file-actions">
                  {file.staged && (
                    <button
                      type="button"
                      className="btn sm"
                      title="Unstage this file"
                      onClick={(e) => {
                        e.stopPropagation();
                        onUnstage(path);
                      }}
                    >
                      <Minus size={11} /> Unstage
                    </button>
                  )}
                  {file.unstaged && (
                    <button
                      type="button"
                      className="btn sm"
                      title="Stage this file"
                      onClick={(e) => {
                        e.stopPropagation();
                        onStage(path);
                      }}
                    >
                      {file.status === "untracked" ? <Plus size={11} /> : <Check size={11} />} Stage
                    </button>
                  )}
                  {(file.staged || file.unstaged) && (
                    <button
                      type="button"
                      className="btn sm ghost"
                      title={file.status === "untracked" ? "Delete this untracked file" : "Discard changes to this file"}
                      onClick={(e) => {
                        e.stopPropagation();
                        onDiscard(file);
                      }}
                    >
                      <RotateCcw size={11} /> Discard
                    </button>
                  )}
                </span>
              )}
              <span className="diff-stat-add">+{file.additions}</span>
              <span className="diff-stat-del">−{file.deletions}</span>
            </div>
            {file.binary ? (
              <div className="diff-hunk-header" style={{ cursor: "default" }}>Binary file — no text diff</div>
            ) : (
              file.hunks.map((hunk, hi) => {
                const hunkSelected = isSelected && selectedHunk === hi;
                return (
                  <div key={hi}>
                    <div
                      className={`diff-hunk-header ${hunkSelected ? "selected" : ""}`}
                      onClick={() => onSelectHunk(path, hi)}
                      title="Select this hunk as AI context"
                    >
                      {hunk.header}
                    </div>
                    <div className="diff-lines">
                      {hunk.lines.map((line, li) => (
                        <div key={li} className={`diff-line ${line.type}`}>
                          <span className="ln">{line.old_line ?? ""}</span>
                          <span className="ln">{line.new_line ?? ""}</span>
                          <span className="sign">
                            {line.type === "added" ? "+" : line.type === "removed" ? "−" : line.type === "meta" ? "\\" : " "}
                          </span>
                          <span className="txt">{line.text}</span>
                        </div>
                      ))}
                    </div>
                  </div>
                );
              })
            )}
          </div>
        );
      })}
    </div>
  );
}
