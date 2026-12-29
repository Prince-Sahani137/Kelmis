# Kelmis backend API

The Rust backend (`src-tauri/src/`) is a Tauri 2 library exposing commands through `invoke` and
events through `listen`. This file is the contract for any frontend.

## Calling conventions

- **Command names** are exactly as listed below (several keep a `_cmd` suffix).
- **Command parameters** are camelCase in JavaScript and snake_case in Rust:
  `invoke("set_api_key", { providerId, key })` → `fn set_api_key(provider_id, key)`.
- **Struct parameters** (`request`, `input`) are serialized as JSON and keep their snake_case
  field names: `invoke("send_chat", { request: { request_id, conversation_id, ... } })`.
- Every fallible command returns `Result<T, String>`; in JS the promise rejects with the string.
- Events are emitted on the Tauri event bus (`@tauri-apps/api/event` `listen`).

## Events

| Event | Payload (snake_case) | When |
| --- | --- | --- |
| `ai-delta` | `{ request_id, channel, delta }` | Each streamed text chunk from `send_chat` (`channel: "chat"`) or `ai_complete` (caller-chosen channel, default `"review"`). |
| `ai-done` | `{ request_id, channel, cancelled, content, message }` | Stream finished. `content` is the full text (partial when `cancelled`). `message` is the persisted assistant `Message` for chat, `null` for `ai_complete` or empty output. |
| `ai-error` | `{ request_id, channel, error }` | Stream failed after the command accepted the request. The user message from `send_chat` is already persisted in this case; only pre-stream validation errors reject the `send_chat` promise without persisting. |
| `agent-event` | `{ run_id, event }` | One parsed harness event (`event.kind`: `info`, `thought`, `read`, `tool`, `write`, `command`, `output`, `error`; plus `title`, `text`, `detail`). |
| `agent-done` | `{ run_id, status, exit_code }` | Agent run ended (`status`: `done` / `error` / `stopped` / `interrupted`). |

## Commands

### Bootstrap

- `get_bootstrap() -> Bootstrap` — `{ projects, active_project, providers, default_provider, default_model, conversations, memories_count, mcp_servers, agent_runs, music, harnesses, harness_paths }`.

### Projects (workspaces)

- `list_projects() -> Project[]` — `{ id, name, path, created }`.
- `add_project(path) -> Project` — path must be an absolute existing folder; canonicalized.
- `remove_project(id)`.
- `set_active_project(id)`.

### Providers & models

- `list_providers() -> ProviderInfo[]` — `{ id, name, kind, base_url, enabled, builtin, requires_key, has_key, models }`; `kind` is `openai` | `anthropic` | `gemini`. API keys are never returned.
- `save_provider(input) -> ProviderInfo` — `input: { id?, name, kind, base_url, enabled }`. Built-in providers cannot be deleted, only disabled/edited.
- `delete_provider(id)` — custom providers only.
- `set_api_key(providerId, key) -> ProviderInfo` — stored in the OS Secret Service (`dev.nivora.desktop`), never in SQLite.
- `delete_api_key(providerId) -> ProviderInfo`.
- `fetch_models(providerId) -> ProviderInfo` — calls the provider's model list endpoint and caches ids.
- `set_default_model(providerId, model)`.

### Chat (streaming)

- `send_chat(request) -> null` — `request: { request_id, conversation_id, provider_id, model, content, project_id? }`.
  Validates, persists the user message, auto-titles new conversations, then streams. Progress arrives
  via `ai-delta` / `ai-done` / `ai-error`. Pinned memories and the active workspace are injected into the system prompt.
  History is limited to the last 40 messages and 240,000 characters.
- `ai_complete(request) -> null` — `request: { request_id, channel?, provider_id, model, system, prompt }`.
  One-shot streaming helper for side panels (git review, explain, etc.). Nothing is persisted.
- `stop_generation(requestId) -> boolean` — requests cancellation of an in-flight `send_chat` / `ai_complete`; resolves `true` if it was active.

### Conversations

- `list_conversations() -> ConversationSummary[]` — `{ id, title, project_id, created, updated, message_count, last_message }`.
- `create_conversation(title?, projectId?) -> Conversation` — `{ id, title, project_id, created, updated }`.
- `get_conversation(id) -> { conversation, messages }` — message: `{ id, conversation_id, role, content, provider_id, model, created }` (`role`: `user` | `assistant`).
- `rename_conversation(id, title)`.
- `delete_conversation(id)`.

### Agents

- `detect_harnesses_cmd() -> HarnessInfo[]` — `{ id, label, executable, model_hint, found, path, version }`; `id`: `opencode` | `claude` | `codex`.
- `set_harness_path(harness, path) -> HarnessInfo[]` — empty path clears the override; non-empty paths must be regular executable files.
- `start_agent_run(request) -> AgentRun` — `request: { harness, workspace, prompt, model }`. The workspace must be a registered project folder. The frontend must show an explicit approval dialog before calling this; harnesses are always launched without auto-approval flags. Output is streamed via `agent-event`, completion via `agent-done`.
- `stop_agent_run(runId)` — sends SIGTERM to the run's process group, then SIGKILL after a grace period.
- `list_agent_runs(limit?) -> AgentRun[]` — `{ id, harness, workspace, prompt, model, status, events_json, created, updated }`; `events_json` is a JSON array of agent events.
- `get_agent_run(id) -> AgentRun | null`.
- `delete_agent_run(id)`.
- Runs left `running` by a crash/forced quit are marked `error` with a `Run interrupted` event on startup.

### MCP marketplace

- `mcp_curated() -> McpCurated[]` — `{ id, name, description, url, publisher, version, auth, token_hint, category }`; `auth`: `none` | `optional` | `required`.
- `list_mcp_servers() -> McpServerInfo[]` — `{ server, tools, has_token, curated }`; server: `{ id, name, description, source, url, transport, publisher, version, auth, enabled, status, created, updated }`; `status`: `installed` | `connecting` | `connected` | `needs_token` | `error`; tool: `{ server_id, name, description, schema, read_only, allowed }`.
- `install_mcp_server(id, token?) -> McpServerInfo` — one-tap install from the curated list; connects immediately when no token is required.
- `add_custom_mcp(input) -> McpServerInfo` — `input: { name, url, description?, token? }`; HTTPS only (HTTP allowed for loopback).
- `connect_mcp_server(id) -> McpServerInfo` — re-runs initialize + `tools/list`.
- `set_mcp_enabled(id, enabled) -> McpServerInfo`.
- `set_mcp_token(id, token) -> McpServerInfo` — token goes to Secret Service (`mcp:<id>`); empty token removes it.
- `remove_mcp_server(id)` — also deletes the stored token and cached tools.
- `call_mcp_tool(serverId, toolName, arguments) -> string` — `arguments` is a JSON string; returns text output capped at 24,000 chars.
- `apply_mcp_to_opencode() -> { path, servers, backup }` — merges enabled servers into `~/.config/opencode/opencode.json` (backup written first; refuses to overwrite invalid JSON).

### Git

- `git_info(projectId) -> GitInfo` — `{ is_repo, branch, root }`.
- `git_log(projectId, limit?) -> GitCommit[]` — `{ sha, author, email, date, subject, ... }`.
- `git_show(projectId, sha) -> CommitDetail` — `{ commit, body, files: DiffFile[] }`.
- `git_working_diff(projectId) -> DiffFile[]` — working tree vs HEAD (includes untracked files).
- `git_review_context(projectId, sha, filePath?, hunkIndex?) -> string` — bounded prompt text for AI review/explain. Pass `sha: "WORKING"` for uncommitted changes.
- `DiffFile`: `{ old_path, new_path, status, binary, hunks, additions, deletions }`; `DiffHunk` contains `header`, `old_start`, `old_lines`, `new_start`, `new_lines`, `lines` (`{ kind, old_no, new_no, text }`).

### Editor & preview

- `list_workspace_files_cmd(projectId) -> string[]` — relative paths, skipping build/hidden folders.
- `read_workspace_file_cmd(projectId, relative) -> FileContent` — `{ relative, text, encoding, eol, language, size }`.
- `write_workspace_file_cmd(projectId, relative, text, encoding, eol) -> FileWriteResult` — `{ relative, size, saved_at }`.
- `create_workspace_file_cmd(projectId, relative) -> FileContent`.
- `delete_workspace_file_cmd(projectId, relative)`.
- `start_preview(projectId) -> PreviewInfo` — `{ url, port, root }`; serves the workspace at `http://127.0.0.1:<port>` with traversal/symlink confinement.
- `stop_preview()`.

All file commands reject traversal, absolute paths, symlink escapes and `.git` internals.

### Memory (Obsidian)

- `list_memories() -> Memory[]` — `{ id, text, category, project, pinned, created, updated }`.
- `add_memory(text, category, project, pinned) -> Memory`.
- `update_memory(id, text, category, project, pinned) -> Memory`.
- `delete_memory(id)`.
- `memory_graph() -> MemoryGraph` — `{ nodes, edges }`.
- `search_memories(query) -> Memory[]`.
- `export_obsidian(vaultDir) -> { dir, files, notes }` — writes markdown notes into the chosen folder.
- `import_obsidian(folder) -> { folder, imported, skipped }` — imports markdown notes into memory.

### Music

- `music_state() -> MusicState` — `{ tracks, current_index, playing, paused, volume, backend, current }`; track: `{ id, path, title, artist, added }`.
- `music_poll() -> MusicState` — call periodically (the UI polls every ~1.5 s); auto-advances when a track ends.
- `music_add_files(paths) -> MusicState`.
- `music_add_folder(folder) -> MusicState` — recursive scan (depth ≤ 4, hidden folders skipped, max 500 tracks).
- `music_remove_track(path) -> MusicState`.
- `music_clear() -> MusicState`.
- `music_play(index) -> MusicState`.
- `music_toggle() -> MusicState` — pauses/resumes the running player, or starts the current track when stopped.
- `music_stop() -> MusicState`.
- `music_next() -> MusicState`, `music_prev() -> MusicState`.
- `music_set_volume(volume) -> MusicState` — 0–100.
- Playback uses `mpv`, falling back to `ffplay`; `backend` is empty when neither is installed.

## Environment variables

- `KELMIS_DATA_DIR` — override the data directory (default `$XDG_DATA_HOME/kelmis`); legacy `NIVORA_DATA_DIR` is still honoured.
- `KELMIS_PROVIDER_<PROVIDER_ID>` e.g. `KELMIS_PROVIDER_OPENAI` (legacy `NIVORA_PROVIDER_*` honoured) — API key override checked before the Secret Service (the key id `provider:openai` becomes `PROVIDER_OPENAI`).
- `KELMIS_MCP_<SERVER_ID>` e.g. `KELMIS_MCP_DEEPWIKI` (legacy `NIVORA_MCP_*` honoured) — MCP token override (key id `mcp:deepwiki` becomes `MCP_DEEPWIKI`; any non-alphanumeric character becomes `_`).

## Orchestration commands

All orchestration commands live in `commands.rs` and are registered in `lib.rs`.

### Sessions (multi-agent)
- `session_list(projectId?, limit?) -> AgentSession[]`
- `session_get(id) -> AgentSession | null`
- `session_start(request) -> AgentSession` — `request`: `{ project_id?, workspace, runtime, model?, prompt, permission_profile?, mcp_access?, worktree_id?, branch?, metadata? }`. Workspace must be the active project or one of its worktrees.
- `session_stop(id)`, `session_interrupt(id)`, `session_input(id, text)`, `session_resume(id, prompt?)`, `session_set_state(id, newState)`
- `session_output(id, limit?) -> SessionOutput[]`, `session_events(id, since?, limit?) -> AppEvent[]`
- `sessions_active() -> [id, pid][]`, `sessions_stop_all() -> number`

### Tasks
- existing `task_list(projectId?)`, `task_create(input)`, `task_delete(id)`, `task_action(id, action)`, `scheduler_tick()`
- `task_update(id, patch)`, `task_depend(id, on, add)`, `task_assign(id, agent)`, `task_history(id) -> SchedulerDecision[]`
- `scheduler_decisions(limit?)`, `scheduler_ready() -> [taskId, decision, reason][]`
- Actions: `queue`, `pause`, `resume`, `retry`, `cancel`.

### Worktrees & conflicts
- `worktree_list(projectId?)`, `worktree_create(projectId, branch, baseRef)`, `worktree_inspect(id)`, `worktree_remove(id)`, `worktree_assign(id, sessionId)`
- `conflict_detect(projectId)`, `conflict_list(projectId)`, `conflict_resolve(id)`

### Checkpoints (Time Machine)
- `checkpoint_list(projectId?)`, `checkpoint_files(id)`, `checkpoint_create(projectId, description, tags)`, `checkpoint_update(id, description?, tags?)`, `checkpoint_delete(id)`
- `checkpoint_plan(projectId, id) -> RestorePlan`, `checkpoint_restore(projectId, id, planHash, confirmed)` (requires `confirmed: true`)
- `checkpoint_compare(a, b)`, `checkpoint_compare_workspace(projectId, id)`

### Verification
- `verify_profiles(projectId?)`, `verify_save_profile(id?, projectId, name, description, checks)`, `verify_delete_profile(id)`
- `verify_run(projectId, profileId, confirmed)` (requires `confirmed: true`), `verify_run_check(projectId, spec, confirmed)`, `verify_rerun(runId, confirmed)`, `verify_cancel(runId)`
- `verify_runs(projectId?)`, `verify_get_run(runId)`, `verify_summary(runId)`

### Permissions, approvals, audit & events
- `permission_list()`, `permission_set(scope, scopeId, permission, granted)`, `permission_check(permission, sessionId, runtime, projectId, workspace) -> bool`
- `approval_history()`, `approval_request(input)`, `approval_cancel(id)`
- `audit_list(query: AuditQuery)`, `audit_prune(keep?)`, `events_since(cursor, projectId?, sessionId?)`, `events_replay(projectId?, sessionId?, fromTs?, toTs?)`, `events_prune(maxRows?)`

### Skills & recipes
- `skills_list(projectId?)`, `skills_catalog()`, `skills_save(input)`, `skills_install(catalogId)`, `skills_set_enabled(id, enabled)`, `skills_delete(id)`
- `skills_executions(skillId?)`, `skills_execute(skillId, projectId, workspace?, runtime, model?, input?, confirmed)` (requires `confirmed: true`)

### Telemetry & diagnostics
- `telemetry_summary() -> TelemetrySummary` — real measured values; `token_usage` / `context_usage` are `null` with an explanatory note unless actually reported.
- `telemetry_metrics(name?, limit?) -> Metric[]`, `telemetry_prune(keep?)`
- `diagnostics_run() -> DiagnosticsReport` — live environment probe with `ok` / `warn` / `fail` checks and fix guidance.

### MCP permissions, STDIO & audit
- `add_stdio_mcp({ name, command, args[], env{}, description? }) -> McpServerInfo` — env values stored in the OS keyring, only key names in the database.
- `mcp_tool_permissions(serverId?)`, `mcp_set_tool_permission(serverId, toolName, scope, scopeId?, allowed, requiresApproval)`
- `mcp_server_permissions()`, `mcp_set_server_permission(serverId, scope, scopeId?, allowed)`
- `mcp_audit(serverId?, limit?) -> McpAuditEntry[]`
- `call_mcp_tool` enforces the most specific tool permission (falling back to server permission, then allow), can require approval (`APPROVAL_REQUIRED:<id>`), supports `http` and `stdio` transports, and logs every call/denial to `mcp_audit`.
