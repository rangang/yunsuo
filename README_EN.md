# YunSuo (云梭)

[English](./README_EN.md) · [简体中文](./README.md)

**A lightweight (~4MB), zero-server-footprint native desktop deployment tool & MCP server** built with Tauri 2 + Rust + Vue 3.

Designed for indie developers, small teams, and AI coding workflows ("vibe coding" with Cursor / Claude Code): configure once, then ship with a single click or an AI prompt — **Build → Package → SFTP / Baota API Upload → Backup → Atomic Swap → Restart → Health Check**, with one-click rollback.

No heavy server-side control plane. Zero extra RAM overhead on your VPS.

## Why YunSuo?

- **Zero Server Footprint**: Unlike Coolify, Dokploy, or Jenkins (which consume 500MB–2GB+ RAM on your VPS), YunSuo runs strictly on your laptop and talks to your servers over SSH/SFTP or Baota Panel API.
- **Built for Non-Docker & Traditional Stacks Too**: Auto-detects frontend projects (`package.json`) and Java projects (`pom.xml` / `build.gradle`, including auto-detecting IntelliJ IDEA bundled Maven) without forcing you to containerize everything.
- **Built-in Local Microservice Runner**: Lightweight alternative to IntelliJ IDEA's Services panel — auto-scans multi-module Maven repos, runs grouped services concurrently, detects/kills port conflicts, and provides one-click **"Copy Error for AI"** stack-trace extraction.
- **AI Agent Ready (Built-in CLI & MCP Server)**: Ships with `yunsuo-cli` (standard stdio MCP Server) sharing the exact same local SQLite database and OS keychain. Let Cursor or Claude Code build, deploy, read sanitized failure logs, and roll back — with a built-in production safety guard (`confirm_prod`) that blocks accidental prod deployments.
- **Atomic Deploys & One-Click Rollback**: Uploads to a staging temp directory, verifies byte size, backs up the previous release (keeping the latest N copies), atomically swaps, restarts, and runs HTTP health checks.
- **Local-First Security**: Passwords, SSH key passphrases, and API tokens are stored in Windows Credential Manager or macOS Keychain — never written in plaintext to SQLite, and automatically masked in logs.

## Tech Stack

| Layer | Technology |
|---|---|
| Desktop Shell | Tauri 2 (~4MB installer) |
| Backend / CLI / MCP | Rust (`russh`, `russh-sftp`, `tokio`, `rusqlite`, `keyring`) |
| Frontend | Vue 3 + TypeScript + Pinia + Vite |
| Platforms | Windows 10/11 (x64) & macOS 10.15+ (Universal) |

## Quick Start (MCP Server for Cursor / Claude Code)

Configure your servers and projects once in the YunSuo desktop app, then build or download `yunsuo-cli` and register it in your AI IDE's MCP config:

```json
{
  "mcpServers": {
    "yunsuo": {
      "command": "/path/to/yunsuo-cli",
      "args": ["mcp"]
    }
  }
}
```

Exposed MCP tools:
- `list_projects` — List configured local projects
- `list_servers` — List configured SSH / Baota servers (credentials never exposed)
- `list_environments` — List deployment targets & `is_prod` flags for a project
- `deploy` — Run the full 7-step deployment pipeline and return sanitized tail logs
- `rollback` — Restore the latest or specified backup snapshot and restart
- `list_history` — Inspect recent deployments, durations, and failed steps

> **Production Safety Guard**: If a target environment is marked `is_prod=true`, `deploy` and `rollback` reject unconfirmed calls until `confirm_prod: true` is explicitly passed after human confirmation.

## Development

Prerequisites: Node.js 18+, Rust toolchain.

```bash
npm install
npm run tauri dev          # Run desktop app in dev mode
npm run build              # Type-check & build frontend
npm run tauri build        # Build desktop installer
cargo build --manifest-path yunsuo-cli/Cargo.toml --target-dir src-tauri/target --release
```

## Download

Get the latest Windows (`.exe`) and macOS Universal (`.dmg`) builds from [GitHub Releases](https://github.com/rangang/yunsuo/releases).

## License

[MIT](./LICENSE)
