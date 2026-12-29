# NIVORA

A native Linux developer workspace that brings multi-model chat, coding agents, git review, an editor with live preview, an MCP marketplace, an Obsidian-style memory graph and a mini music player into one desktop app.

Built with **Rust + Tauri 2 + React 19 + TypeScript + SQLite**.

## Features

- **Chat** — stream responses from any configured provider (OpenAI-compatible, Anthropic, Google Gemini). Switch provider or model at any time, even mid-conversation. Pinned memories are injected as context.
- **Agents** — run OpenCode, Claude Code or Codex inside the active workspace and watch thoughts, file reads, writes, commands, tool calls and output stream live. Every run requires explicit approval; Kelmis never adds auto-approval flags. Runs can be stopped (process group) and deleted.
- **Git** — browse commit history and uncommitted changes, inspect diffs, select a file or hunk as context, and ask the model to review, explain or answer questions about the change in a side panel.
- **Editor & Preview** — file tree, CodeMirror 6 editor with language detection, encoding/EOL preservation, Ctrl+S save, create/delete files, and a local live-preview server bound to `127.0.0.1` with path-traversal confinement.
- **MCP** — curated marketplace of remote Streamable HTTP MCP servers with one-tap install, token storage in the system keyring, tool listing, direct tool calls, and one-click export of enabled servers into OpenCode's config.
- **Memory** — persistent manual memories with categories, project tags, pinning and search, an interactive force-directed graph of notes/categories/projects/wiki-links, and Obsidian vault export/import.
- **Music** — a small one-tap player (also available from the top bar on every page) backed by `mpv` or `ffplay`, with playlist persistence and automatic next-track.
- **Settings** — provider management, API keys, model fetching and default model selection.

## Security model

- **Workspace confinement** — editor, preview and git operations resolve paths inside the selected workspace and reject `..` traversal and symlink escapes.
- **No implicit shell execution** — external agent CLIs only start after an explicit confirmation dialog, and never with auto-approval flags.
- **Secrets in the OS keyring** — provider API keys and MCP tokens are stored in the Linux Secret Service (keyring) under `dev.nivora.desktop`, never in SQLite or logs. `NIVORA_<KEY>` environment variables act as an explicit, non-persistent override for headless use.
- **HTTPS by default** — remote provider and MCP endpoints must use HTTPS; plain HTTP is allowed only for loopback addresses.
- **Strict CSP** — the webview runs with a Content-Security-Policy that only permits local scripts and connections to the Tauri IPC and the loopback preview server.

For the full list of backend commands, events, payloads and environment variables, see [`docs/BACKEND_API.md`](docs/BACKEND_API.md).

## Data locations

- Database: `$XDG_DATA_HOME/nivora/nivora.db` (usually `~/.local/share/nivora/nivora.db`)
- Secrets: Linux Secret Service, service `dev.nivora.desktop`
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

- Binary: `src-tauri/target/release/nivora`
- Debian package: `src-tauri/target/release/bundle/deb/Kelmis_0.1.0_amd64.deb`

## Requirements

- Rust (stable), Node 24+, pnpm
- Tauri 2 Linux dependencies: `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libsoup-3.0-dev`, `libdbus-1-dev`, `libssl-dev`, `librsvg2-dev`
- Optional: `mpv` or `ffmpeg` (`ffplay`) for music playback; `opencode`, `claude` and/or `codex` CLIs for agent runs
