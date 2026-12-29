import { invoke } from "@tauri-apps/api/core";

// Hand-mirrored from the Rust structs in src-tauri/src. Keep these in sync with docs/BACKEND_API.md.

export interface Project {
  id: string;
  name: string;
  path: string;
  created: number;
}

export interface Conversation {
  id: string;
  title: string;
  project_id: string;
  created: number;
  updated: number;
}

export interface ConversationSummary extends Conversation {
  message_count: number;
  last_message: string;
}

export interface Message {
  id: string;
  conversation_id: string;
  role: string;
  content: string;
  provider_id: string;
  model: string;
  created: number;
}

export interface ProviderInfo {
  id: string;
  name: string;
  kind: string;
  base_url: string;
  enabled: boolean;
  builtin: boolean;
  requires_key: boolean;
  has_key: boolean;
  models: string[];
}

export interface Memory {
  id: number;
  text: string;
  category: string;
  project: string;
  pinned: boolean;
  created: number;
  updated: number;
}

export interface McpServer {
  id: string;
  name: string;
  description: string;
  source: string;
  url: string;
  transport: string;
  publisher: string;
  version: string;
  auth: string;
  enabled: boolean;
  status: string;
  created: number;
  updated: number;
}

export interface McpTool {
  server_id: string;
  name: string;
  description: string;
  schema: string;
  read_only: boolean;
  allowed: boolean;
}

export interface McpServerInfo {
  server: McpServer;
  tools: McpTool[];
  has_token: boolean;
  curated: boolean;
}

export interface McpCurated {
  id: string;
  name: string;
  description: string;
  url: string;
  publisher: string;
  version: string;
  auth: string;
  token_hint: string;
  category: string;
}

export interface McpApplyResult {
  path: string;
  servers: string[];
  backup: string | null;
}

export interface AgentRun {
  id: string;
  harness: string;
  workspace: string;
  prompt: string;
  model: string;
  status: string;
  events_json: string;
  created: number;
  updated: number;
}

export type AgentEventKind =
  | "info"
  | "thought"
  | "read"
  | "tool"
  | "write"
  | "command"
  | "output"
  | "error";

export interface AgentEvent {
  kind: AgentEventKind;
  title: string;
  text: string;
  detail: string;
}

export interface HarnessInfo {
  id: string;
  label: string;
  executable: string;
  model_hint: string;
  found: boolean;
  path: string;
  version: string;
}

export interface MusicTrack {
  id: number;
  path: string;
  title: string;
  artist: string;
  added: number;
}

export interface MusicState {
  tracks: MusicTrack[];
  current_index: number;
  playing: boolean;
  paused: boolean;
  volume: number;
  backend: string;
  current: MusicTrack | null;
}

export interface GitCommit {
  sha: string;
  author: string;
  email: string;
  date: string;
  subject: string;
}

export type DiffLineType = "context" | "added" | "removed" | "meta";

export interface DiffLine {
  type: DiffLineType;
  text: string;
  old_line: number | null;
  new_line: number | null;
}

export interface DiffHunk {
  header: string;
  old_start: number;
  old_count: number;
  new_start: number;
  new_count: number;
  lines: DiffLine[];
}

export interface DiffFile {
  old_path: string;
  new_path: string;
  status: string;
  binary: boolean;
  hunks: DiffHunk[];
  additions: number;
  deletions: number;
}

export interface CommitDetail {
  commit: GitCommit;
  body: string;
  files: DiffFile[];
}

export interface GitInfo {
  is_repo: boolean;
  branch: string;
  root: string;
}

export interface FileContent {
  relative: string;
  text: string;
  encoding: string;
  eol: string;
  language: string;
  size: number;
}

export interface FileWriteResult {
  relative: string;
  size: number;
  saved_at: number;
}

export interface PreviewInfo {
  url: string;
  port: number;
  root: string;
}

export interface MemoryGraphNode {
  id: string;
  label: string;
  kind: string;
  fact_id: number | null;
}

export interface MemoryGraphEdge {
  from: string;
  to: string;
  label: string;
}

export interface MemoryGraph {
  nodes: MemoryGraphNode[];
  edges: MemoryGraphEdge[];
}

export interface ObsidianExportResult {
  dir: string;
  files: number;
  notes: number;
}

export interface ObsidianImportResult {
  folder: string;
  imported: number;
  skipped: number;
}

export interface Bootstrap {
  projects: Project[];
  active_project: string | null;
  providers: ProviderInfo[];
  default_provider: string;
  default_model: string;
  conversations: ConversationSummary[];
  memories_count: number;
  mcp_servers: McpServerInfo[];
  agent_runs: AgentRun[];
  music: MusicState;
  harnesses: HarnessInfo[];
  harness_paths: Record<string, string>;
}

export interface AiDelta {
  request_id: string;
  channel: string;
  delta: string;
}

export interface AiDone {
  request_id: string;
  channel: string;
  cancelled: boolean;
  content: string;
  message: Message | null;
}

export interface AiError {
  request_id: string;
  channel: string;
  error: string;
}

export interface AgentEventPayload {
  run_id: string;
  event: AgentEvent;
}

export interface AgentDonePayload {
  run_id: string;
  status: string;
  exit_code: number | null;
}

// Every Tauri command the frontend can call. Args are camelCase here and snake_case in Rust (Tauri converts).

export const api = {
  bootstrap: () => invoke<Bootstrap>("get_bootstrap"),

  // Projects
  listProjects: () => invoke<Project[]>("list_projects"),
  addProject: (path: string) => invoke<Project>("add_project", { path }),
  removeProject: (id: string) => invoke<void>("remove_project", { id }),
  setActiveProject: (id: string) => invoke<void>("set_active_project", { id }),

  // Providers
  listProviders: () => invoke<ProviderInfo[]>("list_providers"),
  saveProvider: (input: { id?: string | null; name: string; kind: string; base_url: string; enabled: boolean }) =>
    invoke<ProviderInfo>("save_provider", { input }),
  deleteProvider: (id: string) => invoke<void>("delete_provider", { id }),
  setApiKey: (providerId: string, key: string) => invoke<ProviderInfo>("set_api_key", { providerId, key }),
  deleteApiKey: (providerId: string) => invoke<ProviderInfo>("delete_api_key", { providerId }),
  fetchModels: (providerId: string) => invoke<ProviderInfo>("fetch_models", { providerId }),
  setDefaultModel: (providerId: string, model: string) =>
    invoke<void>("set_default_model", { providerId, model }),

  // Harnesses
  detectHarnesses: () => invoke<HarnessInfo[]>("detect_harnesses_cmd"),
  setHarnessPath: (harness: string, path: string) =>
    invoke<HarnessInfo[]>("set_harness_path", { harness, path }),

  // Chat
  sendChat: (request: {
    request_id: string;
    conversation_id: string;
    provider_id: string;
    model: string;
    content: string;
    project_id?: string | null;
  }) => invoke<void>("send_chat", { request }),
  aiComplete: (request: {
    request_id: string;
    channel?: string;
    provider_id: string;
    model: string;
    system: string;
    prompt: string;
  }) => invoke<void>("ai_complete", { request }),
  stopGeneration: (requestId: string) => invoke<boolean>("stop_generation", { requestId }),
  listConversations: () => invoke<ConversationSummary[]>("list_conversations"),
  createConversation: (title?: string | null, projectId?: string | null) =>
    invoke<Conversation>("create_conversation", { title, projectId }),
  getConversation: (id: string) => invoke<{ conversation: Conversation; messages: Message[] }>("get_conversation", { id }),
  renameConversation: (id: string, title: string) => invoke<void>("rename_conversation", { id, title }),
  deleteConversation: (id: string) => invoke<void>("delete_conversation", { id }),

  // MCP
  mcpCurated: () => invoke<McpCurated[]>("mcp_curated"),
  listMcpServers: () => invoke<McpServerInfo[]>("list_mcp_servers"),
  installMcpServer: (id: string, token?: string | null) =>
    invoke<McpServerInfo>("install_mcp_server", { id, token }),
  addCustomMcp: (input: { name: string; url: string; description?: string | null; token?: string | null }) =>
    invoke<McpServerInfo>("add_custom_mcp", { input }),
  connectMcpServer: (id: string) => invoke<McpServerInfo>("connect_mcp_server", { id }),
  setMcpEnabled: (id: string, enabled: boolean) => invoke<McpServerInfo>("set_mcp_enabled", { id, enabled }),
  setMcpToken: (id: string, token: string) => invoke<McpServerInfo>("set_mcp_token", { id, token }),
  removeMcpServer: (id: string) => invoke<void>("remove_mcp_server", { id }),
  callMcpTool: (serverId: string, toolName: string, args: string) =>
    invoke<string>("call_mcp_tool", { serverId, toolName, arguments: args }),
  applyMcpToOpencode: () => invoke<McpApplyResult>("apply_mcp_to_opencode"),

  // Git
  gitInfo: (projectId: string) => invoke<GitInfo>("git_info", { projectId }),
  gitLog: (projectId: string, limit?: number) => invoke<GitCommit[]>("git_log", { projectId, limit }),
  gitShow: (projectId: string, sha: string) => invoke<CommitDetail>("git_show", { projectId, sha }),
  gitWorkingDiff: (projectId: string) => invoke<DiffFile[]>("git_working_diff", { projectId }),
  gitReviewContext: (projectId: string, sha: string, filePath?: string | null, hunkIndex?: number | null) =>
    invoke<string>("git_review_context", { projectId, sha, filePath, hunkIndex }),

  // Editor & preview
  listWorkspaceFiles: (projectId: string) => invoke<string[]>("list_workspace_files_cmd", { projectId }),
  readWorkspaceFile: (projectId: string, relative: string) =>
    invoke<FileContent>("read_workspace_file_cmd", { projectId, relative }),
  writeWorkspaceFile: (projectId: string, relative: string, text: string, encoding: string, eol: string) =>
    invoke<FileWriteResult>("write_workspace_file_cmd", { projectId, relative, text, encoding, eol }),
  createWorkspaceFile: (projectId: string, relative: string) =>
    invoke<FileContent>("create_workspace_file_cmd", { projectId, relative }),
  deleteWorkspaceFile: (projectId: string, relative: string) =>
    invoke<void>("delete_workspace_file_cmd", { projectId, relative }),
  startPreview: (projectId: string) => invoke<PreviewInfo>("start_preview", { projectId }),
  stopPreview: () => invoke<void>("stop_preview"),

  // Memory
  listMemories: () => invoke<Memory[]>("list_memories"),
  addMemory: (text: string, category: string, project: string, pinned: boolean) =>
    invoke<Memory>("add_memory", { text, category, project, pinned }),
  updateMemory: (id: number, text: string, category: string, project: string, pinned: boolean) =>
    invoke<Memory>("update_memory", { id, text, category, project, pinned }),
  deleteMemory: (id: number) => invoke<void>("delete_memory", { id }),
  memoryGraph: () => invoke<MemoryGraph>("memory_graph"),
  searchMemories: (query: string) => invoke<Memory[]>("search_memories", { query }),
  exportObsidian: (vaultDir: string) => invoke<ObsidianExportResult>("export_obsidian", { vaultDir }),
  importObsidian: (folder: string) => invoke<ObsidianImportResult>("import_obsidian", { folder }),

  // Music
  musicState: () => invoke<MusicState>("music_state"),
  musicPoll: () => invoke<MusicState>("music_poll"),
  musicAddFiles: (paths: string[]) => invoke<MusicState>("music_add_files", { paths }),
  musicAddFolder: (folder: string) => invoke<MusicState>("music_add_folder", { folder }),
  musicRemoveTrack: (path: string) => invoke<MusicState>("music_remove_track", { path }),
  musicClear: () => invoke<MusicState>("music_clear"),
  musicPlay: (index: number) => invoke<MusicState>("music_play", { index }),
  musicToggle: () => invoke<MusicState>("music_toggle"),
  musicStop: () => invoke<MusicState>("music_stop"),
  musicNext: () => invoke<MusicState>("music_next"),
  musicPrev: () => invoke<MusicState>("music_prev"),
  musicSetVolume: (volume: number) => invoke<MusicState>("music_set_volume", { volume }),

  // Agents
  startAgentRun: (request: { harness: string; workspace: string; prompt: string; model: string }) =>
    invoke<AgentRun>("start_agent_run", { request }),
  stopAgentRun: (runId: string) => invoke<void>("stop_agent_run", { runId }),
  listAgentRuns: (limit?: number) => invoke<AgentRun[]>("list_agent_runs", { limit }),
  getAgentRun: (id: string) => invoke<AgentRun | null>("get_agent_run", { id }),
  deleteAgentRun: (id: string) => invoke<void>("delete_agent_run", { id }),
};

export function errorMessage(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  try {
    return JSON.stringify(e);
  } catch {
    return String(e);
  }
}

export function newRequestId(): string {
  if (typeof crypto !== "undefined" && "randomUUID" in crypto) return crypto.randomUUID();
  return `req-${Date.now()}-${Math.random().toString(36).slice(2)}`;
}
