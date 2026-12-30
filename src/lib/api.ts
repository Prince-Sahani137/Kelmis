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
  activity?: AgentEvent[];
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
  staged?: boolean;
  unstaged?: boolean;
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
  head: string;
  merging: boolean;
  conflicts: string[];
  stash_count: number;
}

export interface GithubPr {
  number: number;
  title: string;
  author: string;
  state: string;
  draft: boolean;
  review_state: string;
  url: string;
  updated_at: string;
}

export interface GithubIssue {
  number: number;
  title: string;
  author: string;
  state: string;
  labels: string[];
  comments: number;
  url: string;
  updated_at: string;
}

export interface GithubCheck {
  name: string;
  status: string;
  conclusion: string;
  url: string;
}

export interface GithubAuthStatus {
  connected: boolean;
  login: string;
}

export interface GithubOverview {
  owner: string;
  repo: string;
  branch: string;
  prs: GithubPr[];
  issues: GithubIssue[];
  checks: GithubCheck[];
  ci_state: string;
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

export interface TextMatch {
  path: string;
  line: number;
  text: string;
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


// ---- orchestration (sessions, tasks, worktrees, checkpoints, verification, skills, telemetry) ----

export interface AgentSession {
  id: string;
  project_id: string;
  workspace: string;
  runtime: string;
  model: string;
  working_dir: string;
  branch: string;
  worktree_id: string;
  state: string;
  pid: number;
  exit_code: number | null;
  permission_profile: string;
  mcp_access: string;
  context: unknown;
  metadata: Record<string, unknown>;
  prompt: string;
  created: number;
  started: number | null;
  ended: number | null;
  last_active: number;
}

export interface SessionOutput {
  id: number;
  session_id: string;
  ts: number;
  stream: string;
  text: string;
}

export interface AppEvent {
  id: string;
  seq: number;
  ts: number;
  kind: string;
  project_id: string;
  session_id: string;
  payload: unknown;
}

export interface Task {
  id: string;
  project_id: string;
  title: string;
  description: string;
  assigned_agent: string;
  session_id: string;
  priority: number;
  status: string;
  created: number;
  updated: number;
  started: number | null;
  ended: number | null;
  retry_count: number;
  max_retries: number;
  error: string;
  verification_status: string;
  related_files: string[];
  parent_id: string;
  requires_approval: boolean;
  permission_profile: string;
  last_decision: string;
  dependencies: string[];
}

export interface TaskInput {
  project_id: string;
  title: string;
  description?: string;
  assigned_agent?: string;
  priority?: number;
  dependencies?: string[];
  max_retries?: number;
  related_files?: string[];
  parent_id?: string;
  requires_approval?: boolean | null;
  permission_profile?: string;
}

export interface SchedulerDecision {
  id: number;
  ts: number;
  task_id: string;
  decision: string;
  reason: string;
}

export interface Worktree {
  id: string;
  project_id: string;
  session_id: string;
  path: string;
  branch: string;
  base_ref: string;
  state: string;
  created: number;
  updated: number;
}

export interface WorktreeStatus {
  worktree: Worktree;
  exists: boolean;
  dirty: boolean;
  changed_files: string[];
  head: string;
  branch: string;
}

export interface Conflict {
  id: string;
  project_id: string;
  kind: string;
  severity: string;
  message: string;
  files: string[];
  sessions: string[];
  detected: number;
  resolved: number | null;
}

export interface Checkpoint {
  id: string;
  project_id: string;
  description: string;
  tags: string[];
  created: number;
  git_commit: string;
  git_branch: string;
  sessions: string[];
  file_summary: unknown;
  snapshot_bytes: number;
  reason: string;
  excluded: string[];
  manifest_hash: string;
  file_count: number;
}

export interface CheckpointFile {
  relative: string;
  hash: string;
  size: number;
  mode: number;
  mtime: number;
}

export interface DiffEntry {
  relative: string;
  kind: string;
  checkpoint_hash: string;
  current_hash: string;
}

export interface CheckpointDiff {
  checkpoint_id: string;
  other_checkpoint_id: string | null;
  workspace: string | null;
  added: DiffEntry[];
  removed: DiffEntry[];
  modified: DiffEntry[];
  unchanged: number;
}

export interface RestorePlan {
  id: string;
  checkpoint_id: string;
  workspace: string;
  created: number;
  plan_hash: string;
  workspace_fingerprint: string;
  creates: { relative: string; hash: string; old_hash: string; size: number; mode: number }[];
  replaces: { relative: string; hash: string; old_hash: string; size: number; mode: number }[];
  deletes: string[];
  excluded: string[];
  warnings: string[];
}

export interface RestoreResult {
  checkpoint_id: string;
  plan_hash: string;
  created: number;
  replaced: number;
  deleted: number;
  backup_checkpoint_id: string;
}

export interface CheckSpec {
  id: string;
  name: string;
  program: string;
  args: string[];
  cwd?: string | null;
  timeout_ms?: number | null;
}

export interface VerificationProfile {
  id: string;
  project_id: string;
  name: string;
  description: string;
  checks: CheckSpec[];
  created: number;
  updated: number;
}

export interface VerificationCheck {
  id: string;
  run_id: string;
  check_id: string;
  name: string;
  program: string;
  args: string[];
  cwd: string;
  status: string;
  exit_code: number | null;
  timed_out: boolean;
  cancelled: boolean;
  duration_ms: number;
  output: string;
  error_output: string;
  started: number | null;
  ended: number | null;
}

export interface VerificationRun {
  id: string;
  project_id: string;
  profile_id: string;
  task_id: string;
  session_id: string;
  commit_sha: string;
  checkpoint_id: string;
  status: string;
  started: number | null;
  ended: number | null;
  created: number;
  checks: VerificationCheck[];
}

export interface VerificationSummary {
  run_id: string;
  status: string;
  passed: number;
  failed: number;
  skipped: number;
  cancelled: number;
  timed_out: number;
  running: number;
}

export interface PermissionGrant {
  scope: string;
  scope_id: string;
  permission: string;
  granted: boolean;
}

export interface Approval {
  id: string;
  session_id: string;
  project_id: string;
  action: string;
  executable: string;
  args: string[];
  cwd: string;
  target_paths: string[];
  permissions: string[];
  params: unknown;
  explanation: string;
  action_hash: string;
  status: string;
  created: number;
  expires: number;
  decided_at: number | null;
  decided_by: string;
  decision_note: string;
  used_at: number | null;
}

export interface AuditEntry {
  id: number;
  ts: number;
  actor: string;
  action: string;
  target: string;
  workspace: string;
  outcome: string;
  detail: string;
}

export interface AuditQuery {
  action?: string | null;
  workspace?: string | null;
  actor?: string | null;
  from_ts?: number | null;
  to_ts?: number | null;
  limit?: number | null;
  offset?: number | null;
}

export interface Skill {
  id: string;
  kind: string;
  name: string;
  description: string;
  publisher: string;
  version: string;
  source: string;
  manifest: Record<string, unknown>;
  enabled: boolean;
  installed: boolean;
  integrity: string;
  project_id: string;
  runtime_compat: string[];
  required_tools: string[];
  required_permissions: string[];
  created: number;
  updated: number;
}

export interface SkillInput {
  id?: string | null;
  kind: string;
  name: string;
  description?: string;
  publisher?: string;
  version?: string;
  manifest: Record<string, unknown>;
  enabled?: boolean | null;
  project_id?: string;
  runtime_compat?: string[];
  required_tools?: string[];
  required_permissions?: string[];
}

export interface SkillExecution {
  id: string;
  skill_id: string;
  project_id: string;
  session_id: string;
  status: string;
  started: number;
  ended: number | null;
  result: Record<string, unknown>;
}

export interface Metric {
  id: number;
  ts: number;
  name: string;
  value: number;
  unit: string;
  source: string;
  kind: string;
  provider: string;
  runtime: string;
  session_id: string;
  project_id: string;
}

export interface CountItem {
  label: string;
  count: number;
}

export interface TelemetrySummary {
  generated_at: number;
  db_bytes: number;
  process_rss_bytes: number;
  messages: number;
  conversations: number;
  sessions_total: number;
  sessions_active: number;
  sessions_by_runtime: CountItem[];
  sessions_by_state: CountItem[];
  events_total: number;
  tool_calls: number;
  shell_commands: number;
  output_chars: number;
  verification_runs: number;
  verification_failed_checks: number;
  checkpoints: number;
  worktrees: number;
  mcp_calls: number;
  token_usage: number | null;
  token_usage_note: string;
  context_usage: number | null;
  context_usage_note: string;
  recent_metrics: Metric[];
}

export interface DiagnosticCheck {
  id: string;
  label: string;
  status: string;
  detail: string;
  fix: string;
}

export interface DiagnosticsReport {
  generated_at: number;
  os: string;
  ok: number;
  warnings: number;
  failures: number;
  checks: DiagnosticCheck[];
}

export interface ToolPermission {
  server_id: string;
  tool_name: string;
  scope: string;
  scope_id: string;
  allowed: boolean;
  requires_approval: boolean;
}

export interface ServerPermission {
  server_id: string;
  scope: string;
  scope_id: string;
  allowed: boolean;
}

export interface McpAuditEntry {
  id: number;
  ts: number;
  server_id: string;
  tool_name: string;
  action: string;
  outcome: string;
  detail: string;
  duration_ms: number;
}

export interface SessionRequest {
  project_id?: string;
  workspace: string;
  runtime: string;
  model?: string;
  prompt: string;
  permission_profile?: string;
  mcp_access?: string;
  worktree_id?: string;
  branch?: string;
  metadata?: unknown;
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

export interface AiActivity {
  request_id: string;
  channel: string;
  index: number;
  event: AgentEvent;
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
  gitCheckoutCommit: (projectId: string, sha: string) => invoke<string>("git_checkout_commit", { projectId, sha }),
  gitShow: (projectId: string, sha: string) => invoke<CommitDetail>("git_show", { projectId, sha }),
  gitWorkingDiff: (projectId: string) => invoke<DiffFile[]>("git_working_diff", { projectId }),
  gitReviewContext: (projectId: string, sha: string, filePath?: string | null, hunkIndex?: number | null) =>
    invoke<string>("git_review_context", { projectId, sha, filePath, hunkIndex }),

  gitBranches: (projectId: string) => invoke<string[]>("git_branches", { projectId }),
  gitAction: (projectId: string, action: "commit" | "commit_push" | "pull" | "switch" | "create", arg = "") =>
    invoke<string>("git_action", { projectId, action, arg }),
  gitStage: (projectId: string, filePath: string) => invoke<void>("git_stage", { projectId, filePath }),
  gitUnstage: (projectId: string, filePath: string) => invoke<void>("git_unstage", { projectId, filePath }),
  gitDiscard: (projectId: string, filePath: string, oldPath?: string | null) =>
    invoke<void>("git_discard", { projectId, filePath, oldPath: oldPath ?? null }),
  gitStageAll: (projectId: string) => invoke<void>("git_stage_all", { projectId }),
  gitUnstageAll: (projectId: string) => invoke<void>("git_unstage_all", { projectId }),
  gitMerge: (projectId: string, branch: string) => invoke<string>("git_merge", { projectId, branch }),
  gitMergeContinue: (projectId: string) => invoke<string>("git_merge_continue", { projectId }),
  gitMergeAbort: (projectId: string) => invoke<string>("git_merge_abort", { projectId }),
  gitStash: (projectId: string) => invoke<string>("git_stash", { projectId }),
  gitStashPop: (projectId: string) => invoke<string>("git_stash_pop", { projectId }),

  // GitHub
  githubTokenStatus: () => invoke<GithubAuthStatus>("github_token_status"),
  githubSetToken: (token: string) => invoke<string>("github_set_token", { token }),
  githubClearToken: () => invoke<void>("github_clear_token"),
  githubOverview: (projectId: string) => invoke<GithubOverview>("github_overview", { projectId }),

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
  searchWorkspaceText: (projectId: string, query: string, limit?: number) =>
    invoke<TextMatch[]>("search_workspace_text_cmd", { projectId, query, limit }),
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

  // Agent sessions / orchestration
  listSessions: (projectId?: string | null, limit?: number) => invoke<AgentSession[]>("session_list", { projectId, limit }),
  getSession: (id: string) => invoke<AgentSession | null>("session_get", { id }),
  startSession: (request: SessionRequest) => invoke<AgentSession>("session_start", { request }),
  stopSession: (id: string) => invoke<AgentSession>("session_stop", { id }),
  interruptSession: (id: string) => invoke<boolean>("session_interrupt", { id }),
  sessionOutput: (id: string, limit?: number) => invoke<SessionOutput[]>("session_output", { id, limit }),
  sessionEvents: (id: string, since?: number, limit?: number) => invoke<AppEvent[]>("session_events", { id, since, limit }),
  resumeSession: (id: string, prompt?: string | null) => invoke<AgentSession>("session_resume", { id, prompt }),
  sendSessionInput: (id: string, text: string) => invoke<void>("session_input", { id, text }),
  stopAllSessions: () => invoke<number>("sessions_stop_all"),

  // Tasks
  listTasks: (projectId?: string | null) => invoke<Task[]>("task_list", { projectId }),
  createTask: (input: TaskInput) => invoke<Task>("task_create", { input }),
  updateTask: (id: string, patch: Partial<TaskInput> & { id?: string }) => invoke<Task>("task_update", { id, patch }),
  deleteTask: (id: string) => invoke<void>("task_delete", { id }),
  taskAction: (id: string, action: string) => invoke<Task | null>("task_action", { id, action }),
  taskDepend: (id: string, on: string, add: boolean) => invoke<Task>("task_depend", { id, on, add }),
  taskAssign: (id: string, agent: string) => invoke<Task>("task_assign", { id, agent }),
  taskHistory: (id: string) => invoke<SchedulerDecision[]>("task_history", { id }),
  schedulerTick: () => invoke<void>("scheduler_tick"),
  schedulerDecisions: (limit?: number) => invoke<SchedulerDecision[]>("scheduler_decisions", { limit }),

  // Worktrees & conflicts
  listWorktrees: (projectId?: string | null) => invoke<Worktree[]>("worktree_list", { projectId }),
  createWorktree: (projectId: string, branch: string, baseRef: string) => invoke<Worktree>("worktree_create", { projectId, branch, baseRef }),
  inspectWorktree: (id: string) => invoke<WorktreeStatus>("worktree_inspect", { id }),
  removeWorktree: (id: string) => invoke<void>("worktree_remove", { id }),
  assignWorktree: (id: string, sessionId: string) => invoke<Worktree>("worktree_assign", { id, sessionId }),
  detectConflicts: (projectId: string) => invoke<Conflict[]>("conflict_detect", { projectId }),
  listConflicts: (projectId: string) => invoke<Conflict[]>("conflict_list", { projectId }),
  resolveConflict: (id: string) => invoke<void>("conflict_resolve", { id }),

  // Checkpoints / time machine
  listCheckpoints: (projectId?: string | null) => invoke<Checkpoint[]>("checkpoint_list", { projectId }),
  checkpointFiles: (id: string) => invoke<CheckpointFile[]>("checkpoint_files", { id }),
  createCheckpoint: (projectId: string, description: string, tags: string[]) => invoke<Checkpoint>("checkpoint_create", { projectId, description, tags }),
  updateCheckpoint: (id: string, description?: string | null, tags?: string[] | null) => invoke<Checkpoint>("checkpoint_update", { id, description, tags }),
  planRestore: (projectId: string, id: string) => invoke<RestorePlan>("checkpoint_plan", { projectId, id }),
  restoreCheckpoint: (projectId: string, id: string, planHash: string, confirmed: boolean) => invoke<RestoreResult>("checkpoint_restore", { projectId, id, planHash, confirmed }),
  deleteCheckpoint: (id: string) => invoke<void>("checkpoint_delete", { id }),
  compareCheckpoints: (a: string, b: string) => invoke<CheckpointDiff>("checkpoint_compare", { a, b }),
  compareCheckpointWorkspace: (projectId: string, id: string) => invoke<CheckpointDiff>("checkpoint_compare_workspace", { projectId, id }),

  // Verification
  verifyProfiles: (projectId?: string | null) => invoke<VerificationProfile[]>("verify_profiles", { projectId }),
  verifySaveProfile: (input: { id?: string | null; project_id: string; name: string; description: string; checks: CheckSpec[] }) =>
    invoke<VerificationProfile>("verify_save_profile", { id: input.id, projectId: input.project_id, name: input.name, description: input.description, checks: input.checks }),
  verifyDeleteProfile: (id: string) => invoke<void>("verify_delete_profile", { id }),
  verifyRun: (projectId: string, profileId: string, confirmed: boolean) => invoke<VerificationRun>("verify_run", { projectId, profileId, confirmed }),
  verifyRerun: (runId: string, confirmed: boolean) => invoke<VerificationRun>("verify_rerun", { runId, confirmed }),
  verifyRuns: (projectId?: string | null) => invoke<VerificationRun[]>("verify_runs", { projectId }),
  verifyGetRun: (runId: string) => invoke<VerificationRun | null>("verify_get_run", { runId }),
  verifyCancel: (runId: string) => invoke<void>("verify_cancel", { runId }),
  verifySummary: (runId: string) => invoke<VerificationSummary>("verify_summary", { runId }),
  verifyRunCheck: (projectId: string, spec: CheckSpec, confirmed: boolean) => invoke<VerificationRun>("verify_run_check", { projectId, spec, confirmed }),

  // Permissions / approvals / audit / events
  listPermissions: () => invoke<PermissionGrant[]>("permission_list"),
  setPermission: (scope: string, scopeId: string, permission: string, granted: boolean) => invoke<void>("permission_set", { scope, scopeId, permission, granted }),
  permissionCheck: (permission: string, sessionId: string, runtime: string, projectId: string, workspace: string) =>
    invoke<boolean>("permission_check", { permission, sessionId, runtime, projectId, workspace }),
  listApprovals: () => invoke<Approval[]>("list_approvals"),
  approvalHistory: () => invoke<Approval[]>("approval_history"),
  decideApproval: (id: string, approve: boolean, note: string) => invoke<void>("decide_approval", { id, approve, note }),
  cancelApproval: (id: string) => invoke<void>("approval_cancel", { id }),
  auditList: (query: AuditQuery) => invoke<AuditEntry[]>("audit_list", { query }),
  auditPrune: (keep?: number) => invoke<number>("audit_prune", { keep }),
  eventsSince: (cursor: number, projectId?: string | null, sessionId?: string | null) => invoke<AppEvent[]>("events_since", { cursor, projectId, sessionId }),
  eventsReplay: (projectId?: string | null, sessionId?: string | null, fromTs?: number | null, toTs?: number | null) =>
    invoke<AppEvent[]>("events_replay", { projectId, sessionId, fromTs, toTs }),
  eventsPrune: (maxRows?: number | null) => invoke<number>("events_prune", { maxRows }),

  // Skills & recipes
  listSkills: (projectId?: string | null) => invoke<Skill[]>("skills_list", { projectId }),
  skillsCatalog: () => invoke<Skill[]>("skills_catalog"),
  saveSkill: (input: SkillInput) => invoke<Skill>("skills_save", { input }),
  installSkill: (catalogId: string) => invoke<Skill>("skills_install", { catalogId }),
  setSkillEnabled: (id: string, enabled: boolean) => invoke<Skill>("skills_set_enabled", { id, enabled }),
  deleteSkill: (id: string) => invoke<void>("skills_delete", { id }),
  skillExecutions: (skillId?: string | null) => invoke<SkillExecution[]>("skills_executions", { skillId }),
  executeSkill: (args: { skill_id: string; project_id: string; workspace?: string | null; runtime: string; model?: string | null; input?: string | null; confirmed: boolean }) =>
    invoke<SkillExecution>("skills_execute", { skillId: args.skill_id, projectId: args.project_id, workspace: args.workspace, runtime: args.runtime, model: args.model, input: args.input, confirmed: args.confirmed }),

  // Telemetry & diagnostics
  telemetrySummary: () => invoke<TelemetrySummary>("telemetry_summary"),
  telemetryMetrics: (name?: string | null, limit?: number) => invoke<Metric[]>("telemetry_metrics", { name, limit }),
  telemetryPrune: (keep?: number) => invoke<number>("telemetry_prune", { keep }),
  runDiagnostics: () => invoke<DiagnosticsReport>("diagnostics_run"),

  // MCP permissions / audit / stdio
  mcpToolPermissions: (serverId?: string | null) => invoke<ToolPermission[]>("mcp_tool_permissions", { serverId }),
  setMcpToolPermission: (serverId: string, toolName: string, scope: string, scopeId: string | null, allowed: boolean, requiresApproval: boolean) =>
    invoke<void>("mcp_set_tool_permission", { serverId, toolName, scope, scopeId, allowed, requiresApproval }),
  mcpServerPermissions: () => invoke<ServerPermission[]>("mcp_server_permissions"),
  setMcpServerPermission: (serverId: string, scope: string, scopeId: string | null, allowed: boolean) =>
    invoke<void>("mcp_set_server_permission", { serverId, scope, scopeId, allowed }),
  mcpAudit: (serverId?: string | null, limit?: number) => invoke<McpAuditEntry[]>("mcp_audit", { serverId, limit }),
  addStdioMcp: (input: { name: string; command: string; args: string[]; env: Record<string, string>; description?: string }) =>
    invoke<McpServerInfo>("add_stdio_mcp", { input }),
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
