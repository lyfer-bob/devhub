# DevHub — instructions for Claude Code

DevHub is a local-first app for a single developer that replaces Postman, SourceTree, the Claude Code terminal window, Notion task tracking, Google Calendar, and monthly timesheet paperwork. It is a **desktop app for macOS and Windows only** (Tauri 2). Browser/web support was dropped in Phase 11 (decision 2026-12-15, see `docs/PHASE11.md`).

Code, comments, commit messages and identifiers are in English (the UI is English with Thai as a second language: write both, `t('Save', 'บันทึก')` from `@devhub/shared`, `t(...)` / `tr!(...)` from `crates/devhub-core/src/i18n.rs`, produced at render time). Personal, machine-only instructions can go in a git-ignored `CLAUDE.local.md`.

## Source of truth (read these before any work)

| File | What it is |
| --- | --- |
| `docs/PLAN.md` | Full development plan: architecture, every page's features, security, performance, roadmap. **Authoritative for scope and behaviour.** |
| `docs/PROPOSAL.md` | Proposal, v1 scope (in / out), success metrics, storyboard of a working day. |
| `docs/TASKS.md` | Phase-by-phase checklist. Work through it in order and tick items as they are done. |
| `docs/demo.html` | Clickable visual mockup of every page. **Authoritative for look, layout, wording and interactions.** Open it in a browser and match it. |

If PLAN.md and demo.html disagree, follow demo.html for UI and PLAN.md for behaviour, and tell the user about the mismatch.

## Architecture (do not change without asking)

- **Frontend** `apps/web`: React 19 + TypeScript + Vite, Tailwind CSS + Radix, TanStack Router/Query/Virtual, Zustand, cmdk, CodeMirror 6 + `@codemirror/merge`.
- **Core** `crates/devhub-core` (Phase 11): Rust. Does all disk, network and secret work behind one request router (`method + path + JSON`, same shapes as the old server). The UI never holds a real token.
- **Desktop** `apps/desktop`: Tauri 2. The UI is bundled in the app and reaches the core through one Tauri command (`api`) plus Tauri events. No HTTP server for the UI.
- **Claude sidecar** `apps/sidecar`: a small Node process only for the Claude Agent SDK (TypeScript/Python only), talking to the core over stdio.
- **Storage**: SQLite (`rusqlite`, same schema/file as before) for cache/history/timesheet; secrets only in the OS keychain (`keyring` crate).
- **Dev/test only** `crates/devhub-testserver` (HTTP wrapper around the real core for Playwright) and `packages/fakes` (fake Notion/Google/GitHub/Telegram). Never shipped. The old Hono server `apps/server` was removed in Phase 11.8.
- **Shared** `packages/shared` (types + zod schemas), `packages/ui` (design tokens + components).
- Monorepo: pnpm workspaces + Turborepo + Cargo workspace. Tests: `cargo test` + Vitest (unit) + Playwright (E2E against the dev-only `devhub-testserver`, which wraps the real core with fakes; Chromium and WebKit). `tauri-driver` on Windows is planned.

## Integrations (how each one authenticates)

| Service | Method | Notes |
| --- | --- | --- |
| Notion | User pastes internal integration token | API version `2025-09-03`+ uses **data sources** (`/v1/data_sources/{id}/query`). Rate limit ~3 req/s: cache in SQLite, queue requests, honour `Retry-After`. Never write computed points back to Notion. |
| Google Calendar/Meet | "Sign in with Google" — OAuth 2.0 desktop flow, system browser, loopback `127.0.0.1` redirect, **PKCE**, scope `calendar.readonly` | Meet link from `hangoutLink` / `conferenceData.entryPoints`. Use `syncToken` for incremental sync. |
| GitHub | Reuses the GitHub CLI login (`gh auth token`); no OAuth app, no client secret | Only needed for PR/CI status. Local git history uses the `git` CLI directly. |
| Claude | **No "Sign in with Claude" button** (Anthropic does not allow third-party claude.ai login). Use the Claude Code login already on the machine (personal use, under Anthropic's terms), or an API key the user pastes (use an API key for anything you distribute). | Claude Agent SDK `@anthropic-ai/claude-agent-sdk`: `query()` with streaming input, `listSessions()` / `getSessionMessages()`, `resume` / `fork`, `canUseTool` for approvals, `interrupt()`, `setPermissionMode()`. `cwd` must match the project folder. |
| Telegram | User pastes bot token, then a 6-digit pairing code | Long polling (`getUpdates`), no public URL. Reply only to the paired user ID. Messages max 4,096 chars: split or send as file. Approvals via inline keyboard `callback_query`. |

All connections are managed on the **Connections** page (its **Setup wizard** opens only by hand; see demo.html).

## Business rules (exact)

- **Timesheet**: Mon–Fri total is exactly **8 h/day**. The hours **follow the sprint points** (user decision 2026-12-26, `docs/POINTS.md` §8): 2 points = 8 h; a day lists exactly the tasks with points on that day, rounded to 0.5 h, summing to exactly 8. **A task was worked on when code was committed for it that day or the text of its Notion page changed** (test results, a new scope); a changed status alone and Claude sessions never count (user rules 2026-12-30, `docs/POINTS.md` §5). Sat/Sun = 0 unless there is OT. Leave days and company holidays = 0 h and show the leave type from Notion. Each record: `date, taskId, projectName, projectCode, manHour`. Monthly summary + Excel/CSV export. Manual overrides are stored locally.
- **Points** (**important — full rules in `docs/POINTS.md`, read it before touching points/timesheet code**): a full working day (Mon–Fri) = **2 points** (`dayPoints`, configurable); half-day leave = 1; Break Down, leave, holidays, weekends = 0; reported OT = hours ÷ 4 on top. Without OT a day's tasks never add up to more than 2. A day's points are split between its tasks by hours × difficulty (1–5, from a mapped Notion property, else estimated, default 3), in steps of 0.25, each task at least 0.25. Sprint capacity = the same rule over the sprint's days (normally 10 × 2 − 2 for Break Down = 18; the Break Down day is the sprint's first day, from the calendar, else its first weekday). **The current sprint's points count only its days up to today** (man-days so far × 2; user decision 2026-12-24); days ahead only show in the capacity. Only tasks in that sprint per Notion's Sprint relation count, and in the current sprint only the statuses in `pointStatuses` (empty = all); a day so far without work on a counted task goes with the tasks of the next day that has some (else the last one), so the tasks add up to the points so far. The person filter (top bar; `docs/POINTS.md` §7) picks whose tasks and days count; the user's own commits, changed texts and manual hours never count for someone else, whose days come from Notion statuses. Display only.
- **Daily report** (Telegram, PLAN.md): only tasks with code written in the work hours or named overtime; no status-only, document-only or locked tasks; no test results or work outside the scope of the task; headings with short points.

Current defaults: half-day leave = 4 h, OT uncapped.

## Non-negotiable security rules

1. Secrets live only in the OS keychain. Never in localStorage, `.env`, SQLite, logs, or the UI (UI only sees "connected / not connected"). The optional `.env` in the app data folder holds plain settings only and refuses anything that looks like a secret (`envfile.rs`). Before publishing run `pnpm check:secrets`; publish only through `pnpm export:public` (fresh history).
2. The app opens no listening port for the UI (Tauri IPC only; the OAuth loopback listens only while signing in). The dev-only test server binds `127.0.0.1`, needs a per-launch token, checks `Host`/`Origin`, and is never shipped.
3. Claude permission mode defaults to `auto` (the SDK's classifier approves routine calls and asks when unsure; same as Claude Code); `default` (ask before Bash/Edit) is one click away. Runs from Telegram use `auto` until the user picks `default`, `acceptEdits` or `plan` with `/mode` (user decision 2026-12-25); "Allow all in this session" on the phone never covers dangerous commands, MCP bursts or questions. Never `bypassPermissions` or `dontAsk`. Deny rules for `rm -rf`, `git push --force`, reading `.env` run first in every mode; Bash commands are split into the commands that really run (`claude/shell.rs`), and ones DevHub cannot read (command name from a variable not set in the same command, `eval` of a variable, `curl … | sh`) ask in every mode except `auto`, where Claude Code's classifier decides (user decision 2026-12-23). More than 40 MCP calls within a minute ask in every mode (`claude/mcp.rs`); single MCP writes get no question of their own (user decision 2026-12-24). A folder that brings its own Claude Code settings, `.mcp.json`, git programs or hooks is asked about once ("Do you trust this folder?"); nothing starts Claude Code there before that (`claude/trust.rs`). Git commands that change the repo get an undo point first. Notion tasks in a status of `DEVHUB_LOCKED_STATUSES` belong to the lead: neither DevHub nor Claude in it changes them or moves a task there (`notion/lock.rs`; user rule 2026-12-24).
4. Imported collection scripts run in a sandbox (QuickJS in a worker): no fs, limited network, timeout.
5. Render untrusted HTML (API responses, Notion, commit messages) sanitised or in a sandboxed iframe. CSP without `unsafe-eval`.
6. Telegram bot: allowlist + pairing, never send secrets or `.env` content, confirm dangerous commands, log every bot command, kill switch.
7. Tauri capabilities: least privilege per window.

## Performance budgets (`pnpm perf`; CI checks the bundle size)

Page switch < 100 ms · Cmd+K < 50 ms · git graph of 50k commits: first rows < 300 ms, 60 fps scroll · 200-file diff never freezes (lazy-mount editors) · initial JS < 300 KB gzip · desktop cold start < 1 s · idle RAM < 200 MB. Heavy work (lane layout, diff parsing) in Web Workers; virtualise all long lists; cache-first UI.

## How to work

1. Work **one phase at a time** in the order of `docs/TASKS.md`. Do not start the next phase until the current phase's "Done when" items pass.
2. Before coding a phase, read its section in `docs/PLAN.md` and the matching screen in `docs/demo.html`, then post a short plan to the user.
3. Stop and ask the user when a change would affect security rules or architecture.
4. Write tests with each feature. Work is done only when it is **proven** to work (user rule 2026-12-29):
   - A bug: make it happen first, then show in the same way that it is gone, and keep a test for it.
   - Every check passes: format, lint, typecheck, unit tests, `cargo test`, clippy and the E2E tests of what changed (all of `pnpm check` before a release). One that fails or cannot run is told to the user, and the work is not called done.
   - What can be seen on a screen is used for real (the app, or the test server with the fakes) and captured, a change before and after. Look at the captures. Without a screen, show the real output.
   - Captures hold made-up data only, or stay out of the repo (scratch folder); never secrets.
   - The report says what was tested, the result of each, and what is **not** tested yet.
5. Tick items in `docs/TASKS.md` and add a line to `CHANGELOG.md` for user-visible changes. A change that users can see updates `docs/demo.html` and the docs **in the same piece of work**, not later. If that is not possible, say so to the user and write `OPEN: …` in the work log.
6. Releases follow `docs/RELEASING.md`, in order. Wait until every session working on this project is finished and its work is merged, so everything goes out together (user rule 2026-12-23). Nothing is pushed, tagged or released until every check there has passed, and the user says yes to each push and each release. Its step 3 (source, demo, screenshots, comments, docs, config, security) is a real look at each part, never ticked from memory; tell the user what each part showed before asking for the yes.
7. Keep commits small with clear messages. Do not commit secrets, `.env`, or the SQLite database.
