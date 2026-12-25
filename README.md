<div align="center">

# DevHub

**One desktop app for a developer's whole day.**
API client · Git viewer · Claude Code · Notion tasks · Google Calendar · timesheet and sprint points · Telegram approvals

[![Version](https://img.shields.io/badge/version-1.4.0-6C5CE7)](CHANGELOG.md)
![macOS](https://img.shields.io/badge/macOS-12%2B-000000?logo=apple&logoColor=white)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6?logo=windows&logoColor=white)
![Tauri 2](https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri&logoColor=white)
![Rust](https://img.shields.io/badge/core-Rust-B7410E?logo=rust&logoColor=white)
![React 19](https://img.shields.io/badge/UI-React%2019-61DAFB?logo=react&logoColor=black)
![License: MIT](https://img.shields.io/badge/license-MIT-green)

[Screenshots](#screenshots) · [Install](#install) · [Build from source](#build-from-source) · [Features](#features) · [Security](#security-model-short) · [Full install guide](docs/INSTALL.md)

</div>

---

DevHub is a **local-first** desktop app for macOS and Windows. It replaces the pile of windows a
developer keeps open — Postman, a Git GUI, a Claude Code terminal, Notion, the calendar and the
monthly timesheet spreadsheet — with one fast app. There is no server and no account: your data
stays on your computer and your tokens stay in the OS keychain.

> [!NOTE]
> A personal project, used daily by its author. The UI is in English with a Thai option
> (**EN | ไทย** in the top bar). Builds are unsigned, so the first launch needs one extra click
> ([how](docs/INSTALL.md#1-install-a-ready-made-build)).

<p align="center">
  <img src="docs/screenshots/home.png" alt="DevHub home: today's meetings, tasks in progress, man-hours and sprint points" width="100%">
</p>

## Features

|     | Page             | What it does                                                                                                                                                                                                                                                                |
| --- | ---------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 🔌  | **API client**   | Postman v2.1 and OpenAPI 3 import, environments, search across collections, pre-request/test scripts in a sandbox.                                                                                                                                                          |
| 🌿  | **Git viewer**   | Commit graph that stays smooth on 50k commits, side-by-side diffs, blame, file history, branch compare, clone from a URL.                                                                                                                                                   |
| 🤖  | **Claude Code**  | Claude Agent SDK sessions per project, `auto` permission mode with deny rules that read the real shell commands, undo points before git commands, attachments, find in a session, a model and effort picker, running commands with a Stop button.                           |
| ✅  | **Tasks**        | Your Notion database as board, table or calendar; filter by person; open a task and start a Claude session on its branch in one click; statuses only your lead may change can be locked.                                                                                    |
| 📅  | **Calendar**     | Google Calendar (read-only) with one-click Meet links, the next meeting in the top bar and a reminder 5 minutes before.                                                                                                                                                     |
| ⏱️  | **Timesheet**    | 8 h a day on the tasks of your sprint points (2 points = 8 h), worked out from commits, Claude sessions and status changes; leave and holidays; Excel/CSV export.                                                                                                           |
| 📊  | **Dashboard**    | Week, month and sprint overview, sprint points from hours × difficulty ([rules](docs/POINTS.md)), a copy-ready summary.                                                                                                                                                     |
| 📱  | **Telegram bot** | Pair your phone with a code, pick a Claude session with a tap and just type, answer its questions and approvals with buttons, get a report of your coding each working day and your sprint points at the end of the sprint, change a task's status with a tap, kill switch. |
| ⌘   | **Everywhere**   | ⌘K / Ctrl+K command palette, dark and light themes, English or Thai.                                                                                                                                                                                                        |

See [CHANGELOG.md](CHANGELOG.md) for details and [docs/PLAN.md](docs/PLAN.md) for the full design.

## Screenshots

<table>
  <tr>
    <td width="50%"><b>API client</b><br><img src="docs/screenshots/api.png" alt="API client with a Postman collection, a request and its response"></td>
    <td width="50%"><b>Git viewer</b><br><img src="docs/screenshots/git.png" alt="Git viewer with the commit graph, branches and a diff"></td>
  </tr>
  <tr>
    <td><b>Claude Code</b><br><img src="docs/screenshots/claude.png" alt="Claude session with a plan and a multiple-choice question"></td>
    <td><b>Tasks from Notion</b><br><img src="docs/screenshots/tasks.png" alt="Tasks board from a Notion database"></td>
  </tr>
  <tr>
    <td><b>Calendar</b><br><img src="docs/screenshots/calendar.png" alt="Google Calendar day view with the next meeting and a Join Meet button"></td>
    <td><b>Timesheet</b><br><img src="docs/screenshots/timesheet.png" alt="Monthly timesheet with work, leave and OT"></td>
  </tr>
  <tr>
    <td><b>Sprint points</b><br><img src="docs/screenshots/dashboard.png" alt="Sprint points per task and the last five sprints"></td>
    <td><b>Telegram bot</b><br><img src="docs/screenshots/telegram.png" alt="Telegram bot page with the commands and the paired phone"></td>
  </tr>
  <tr>
    <td><b>Connections</b><br><img src="docs/screenshots/connections.png" alt="Connections page with five connected services"></td>
    <td><b>ภาษาไทย + light theme</b><br><img src="docs/screenshots/home-th-light.png" alt="Home page in Thai with the light theme"></td>
  </tr>
  <tr>
    <td colspan="2">All screenshots use made-up data from the built-in fake services; nothing real is shown. Regenerate them with <code>pnpm --filter @devhub/web screenshots</code>.</td>
  </tr>
</table>

## Install

|                  | macOS                                                                                                                 | Windows                                                                                                 |
| ---------------- | --------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------- |
| **Download**     | [Latest release](https://github.com/lyfer-bob/devhub/releases/latest): `DevHub_<version>_aarch64.dmg` (Apple Silicon) | [Latest release](https://github.com/lyfer-bob/devhub/releases/latest): `DevHub_<version>_x64-setup.exe` |
| **Install**      | Open the `.dmg`, drag DevHub into Applications                                                                        | Run the `.exe` (no admin rights needed)                                                                 |
| **First launch** | System Settings → Privacy & Security → **Open Anyway**                                                                | SmartScreen → **More info → Run anyway**                                                                |

On an Intel Mac, [build it from source](docs/INSTALL.md#build-on-macos).

Then connect Notion, Google Calendar, GitHub, Claude Code and Telegram on the **Connections** page,
in any order (each one is optional; a setup wizard there goes through them one by one). For Claude and GitHub, have
[Claude Code](https://claude.com/claude-code) and the [GitHub CLI](https://cli.github.com) installed
and signed in first.

📖 Full step-by-step guide (accounts, Google OAuth client, uninstall, troubleshooting): **[docs/INSTALL.md](docs/INSTALL.md)**.

## Build from source

You need [Rust](https://rustup.rs) (the version is pinned in `rust-toolchain.toml`),
[Node.js](https://nodejs.org) 24+ and pnpm (`corepack enable`). On Windows, also the Microsoft C++
Build Tools. Build each installer on its own OS.

```bash
git clone https://github.com/lyfer-bob/devhub.git devhub && cd devhub
pnpm install
pnpm --filter @devhub/desktop bundle
```

| OS      | Output                                                                                 |
| ------- | -------------------------------------------------------------------------------------- |
| macOS   | `target/release/bundle/dmg/DevHub_<version>_aarch64.dmg` and `bundle/macos/DevHub.app` |
| Windows | `target\release\bundle\nsis\DevHub_<version>_x64-setup.exe`                            |

No Mac or no Windows PC? The **desktop** GitHub Actions workflow builds both installers for you
(Actions → desktop → Run workflow). Details for every path:
[macOS](docs/INSTALL.md#build-on-macos) · [Windows](docs/INSTALL.md#build-on-windows) ·
[GitHub Actions](docs/INSTALL.md#4-build-both-installers-with-github-actions).

### Developer commands

```bash
pnpm --filter @devhub/desktop app     # quick debug build of the app, no installer
pnpm dev          # DEV ONLY: Vite + the test server (real Rust core, 127.0.0.1, per-launch token)
pnpm check        # format + secret scan + docs check + lint + typecheck + unit tests + E2E (Chromium + WebKit)
cargo test -p devhub-core && cargo clippy --workspace --all-targets -- -D warnings
pnpm perf         # performance budgets against a production build
```

First E2E run on a new machine: `pnpm --filter @devhub/web exec playwright install chromium webkit`.

## Layout

| Path                       | What                                                                                     |
| -------------------------- | ---------------------------------------------------------------------------------------- |
| `apps/desktop`             | Tauri 2 shell: bundled UI, one `api` IPC command, tray, notifications                    |
| `crates/devhub-core`       | Rust core: SQLite, keychain, git, Notion/Google/GitHub, API runner, Telegram bot         |
| `apps/sidecar`             | Node process for the Claude Agent SDK only (stdio JSON lines, shipped as one binary)     |
| `apps/web`                 | React 19 + Vite UI (TanStack Router/Query, Zustand, cmdk, Tailwind), IPC-only build      |
| `crates/devhub-testserver` | DEV/TEST ONLY: HTTP wrapper around the real core for Playwright; never shipped           |
| `packages/fakes`           | DEV/TEST ONLY: fake Notion, Google, GitHub and Telegram APIs for tests                   |
| `packages/shared`          | Types + zod schemas shared by UI and core tests                                          |
| `packages/ui`              | Design tokens (dark/light) and base components; `docs/demo.html` is the clickable mockup |

## Settings file (`.env`, optional)

Plain settings (Google client ID, sprint/point rules, leave names, Break Down keywords) can
live in `.env` in the app data folder (`~/Library/Application Support/DevHub/.env`
on macOS, `%APPDATA%\DevHub\.env` on Windows). Copy `.env.example`, fill in what you need and
`chmod 600` it. **Never put tokens there**: DevHub refuses them; connect services on the
Connections page and they are kept in the OS keychain.

## Security model (short)

Full checklist: [docs/SECURITY.md](docs/SECURITY.md). To report a problem, see [SECURITY.md](SECURITY.md).

- The app opens no listening port: the UI talks to the core over Tauri IPC only (the Google
  sign-in loopback listens on `127.0.0.1` only while signing in). CSP is strict, no `unsafe-eval`;
  the window may call only the `api` command and listen to events.
- Service credentials live only in the OS keychain (service `dev.devhub.app`). SQLite, logs and the
  UI only see "connected / not connected" plus a masked hint like `••••a7f2`.
- One app instance per data folder (file lock).
- The dev-only test server binds `127.0.0.1`, needs a per-launch token, checks `Host`/`Origin`, and
  is never built into the app. Tests and E2E use separate keychain service names
  (`dev.devhub.app.test`, `.e2e`).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)
