# Kelmis

[![Status: under active development](https://img.shields.io/badge/status-under%20active%20development-orange)](#project-status)
[![Built with Tauri 2](https://img.shields.io/badge/built%20with-Tauri%202-24C8DB?logo=tauri&logoColor=white)](https://tauri.app)
[![Rust + React + TypeScript](https://img.shields.io/badge/Rust%20%2B%20React%20%2B%20TypeScript-18181b)](#tech-stack)

Kelmis is a native Linux developer workspace that brings multi-model chat, coding agents, git review, an editor with live preview, an MCP marketplace, an Obsidian-style memory graph and a mini music player into one desktop app.

Built with **Rust + Tauri 2 + React 19 + TypeScript + SQLite**, with a clean light interface (white canvas, hairline borders, ink typography, one blue accent).

## Project status

> **🚧 Under active development**
>
> Kelmis is an early-stage project under active development. Features, data schemas, internal APIs and the UI may change without notice. Expect rough edges, incomplete flows and breaking changes between commits. Back up anything important before pointing Kelmis at a workspace — Time Machine snapshots are local convenience only, not a backup tool.

## Features

- **Chat** — stream responses from any configured provider (OpenAI-compatible, Anthropic, Google Gemini). Switch provider or model at any time, even mid-conversation. Pinned memories are injected as context.
- **Agents** — run OpenCode, Claude Code or Codex inside the active workspace with persistent sessions, resumable history, follow-up input and multi-pane live output (1/2/4 panes). Worktrees isolate parallel agents; conflicts are detected. Every run requires explicit approval; Kelmis never adds auto-approval flags.
- **Tasks** — dependency-aware task queue with priorities, retries, pause/resume and scheduler decision history.
- **Verification** — saved build/test/lint profiles run with explicit confirmation; results, exit codes and output are recorded per run.
- **Time Machine** — local workspace snapshots with diff, restore plan preview and automatic safety backup.
- **Skills & Recipes** — reusable prompt skills and multi-step recipes expanded into task graphs.
- **Telemetry** — real, local-only usage counters (database size, process RSS, sessions, events, output, verification, MCP calls). Token/context metrics show "Unavailable" unless actually reported by a provider.
- **Diagnostics** — environment checks with fix guidance for runtimes, Git, shell, keyring, workspace and music backend.
- **Audit & Activity** — audit log, approval history, event replay and permission grants.
- **Git** — browse commit history and uncommitted changes, inspect diffs, select a file or hunk as context, and ask the model to review, explain or answer questions about the change in a side panel.
- **Editor & Preview** — file tree, CodeMirror 6 editor with language detection, a light syntax theme, encoding/EOL preservation, Ctrl+S save, create/delete files, and a local live-preview server bound to `127.0.0.1` with path-traversal confinement. Selected code can be sent to the model for an inline review.
- **MCP** — curated marketplace of remote Streamable HTTP MCP servers plus custom HTTP and local STDIO servers. Per-tool permissions, approval-gated calls, full local MCP audit log, token/env storage in the system keyring and one-click export to OpenCode's config.
- **Memory** — persistent manual memories with categories, project tags, pinning and search, an interactive force-directed graph of notes/categories/projects/wiki-links, and Obsidian vault export/import.
- **Music** — a small one-tap player (also available from the top bar on every page) backed by `mpv` or `ffplay`, with playlist persistence and automatic next-track.
- **Settings** — provider management, API keys, model fetching and default model selection.

## Tech stack

| Layer | Stack |
| --- | --- |
| Desktop shell | Tauri 2 (Rust) |
| Frontend | React 19, TypeScript, Vite |
| Editor | CodeMirror 6 with a custom light theme |
| Terminal & agents | xterm.js, `opencode` / `claude` / `codex` CLIs |
| Storage | SQLite (local), Linux Secret Service for secrets |
| Fonts | Inter Variable, Reddit Mono (bundled locally, no external font requests) |

## Security model

- **Workspace confinement** — editor, preview and git operations resolve paths inside the selected workspace and reject `..` traversal and symlink escapes.
- **No implicit shell execution** — external agent CLIs only start after an explicit confirmation dialog, and never with auto-approval flags.
- **Secrets in the OS keyring** — provider API keys and MCP tokens are stored in the Linux Secret Service (keyring) under `dev.kelmis.desktop`, never in SQLite or logs. `KELMIS_<KEY>` (legacy `NIVORA_<KEY>` is still honoured) environment variables act as an explicit, non-persistent override for headless use.
- **HTTPS by default** — remote provider and MCP endpoints must use HTTPS; plain HTTP is allowed only for loopback addresses.
- **Strict CSP** — the webview runs with a Content-Security-Policy that only permits local scripts and connections to the Tauri IPC and the loopback preview server.

For the full list of backend commands, events, payloads and environment variables, see [`docs/BACKEND_API.md`](docs/BACKEND_API.md).

## Data locations

- Database: `$XDG_DATA_HOME/kelmis/kelmis.db` (usually `~/.local/share/kelmis/kelmis.db`). Existing Nivora data is copied once on first start.
- Secrets: Linux Secret Service, service `dev.kelmis.desktop`
- OpenCode export: `~/.config/opencode/opencode.json` (a timestamped backup is written first)

## Development

```bash
pnpm install
pnpm tauri dev          # run the app in development
pnpm build              # type-check + build the frontend
cd src-tauri && cargo test   # run backend tests
pnpm tauri build        # produce a release binary and .deb package
```

Build outputs:

- Binary: `src-tauri/target/release/kelmis`
- Debian package: `src-tauri/target/release/bundle/deb/Kelmis_0.1.0_amd64.deb`

## Requirements

- Rust (stable), Node 24+, pnpm
- Tauri 2 Linux dependencies: `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libsoup-3.0-dev`, `libdbus-1-dev`, `libssl-dev`, `librsvg2-dev`
- Optional: `mpv` or `ffmpeg` (`ffplay`) for music playback; `opencode`, `claude` and/or `codex` CLIs for agent runs

## Contributing

Kelmis is in active development and not yet accepting external pull requests. Issues and feedback are welcome — please include your distro, Kelmis version/commit and steps to reproduce.
