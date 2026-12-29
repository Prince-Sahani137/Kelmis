import { createContext, useContext } from "react";
import type { MusicState, Project, ProviderInfo } from "./api";

export type PageId = "chat" | "agents" | "git" | "editor" | "mcp" | "memory" | "music" | "settings" | "tasks" | "terminal";

export type ToastKind = "info" | "error" | "success";

export interface AppShared {
  projects: Project[];
  activeProject: Project | null;
  providers: ProviderInfo[];
  defaultProvider: string;
  defaultModel: string;
  music: MusicState;
  setMusic: (m: MusicState) => void;
  memoriesCount: number;
  refreshMemoriesCount: () => Promise<void>;
  refreshBootstrap: () => Promise<void>;
  refreshProviders: () => Promise<void>;
  setDefaultModel: (providerId: string, model: string) => Promise<void>;
  toast: (message: string, kind?: ToastKind) => void;
  navigate: (page: PageId) => void;
}

export const AppCtx = createContext<AppShared | null>(null);

export function useApp(): AppShared {
  const ctx = useContext(AppCtx);
  if (!ctx) throw new Error("AppCtx is not available");
  return ctx;
}
