# Phase 11 · Desktop-only, Rust core

> The plan as it was written. What shipped differs in places: git goes through the `git` CLI (not
> `gix`), migrations are DevHub's own (not `refinery`) and GitHub uses the `gh` login (no device flow).

Decision (user, 2026-12-15): keep Tauri, drop browser/web support, ship only macOS and Windows.
The local Hono server (Node) is replaced by Rust inside the Tauri app. Node stays only as a small
sidecar for the Claude Agent SDK (TypeScript/Python only).

## Why

- No HTTP server on 127.0.0.1: other local programs, browsers and DNS rebinding can no longer reach
  the app. Session token, Host/Origin checks and CORS are no longer needed. The UI talks to Rust
  through Tauri IPC, limited by per-window capabilities.
- Fewer dependencies (npm tree shrinks to the UI + Claude sidecar).
- Lower idle RAM and faster cold start (no Node at launch; Claude sidecar starts on first use).
- Git graph via `gix` (gitoxide) instead of parsing `git` CLI output.

## Size of the port (today)

| Module | TS lines (src / tests) | HTTP routes |
| --- | --- | --- |
| api (collections, runner, scripts) | 2,231 / 585 | 28 |
| telegram | 1,640 / 201 | 8 |
| claude | 1,476 / 355 | 17 |
| notion | 1,440 / 352 | 13 |
| dashboard (timesheet, points, overview) | 1,047 / 423 | 10 |
| git | 868 / 273 | 12 |
| google | 861 / 209 | 5 |
| db + core (security, secrets, settings, ws) | ~2,000 / ~400 | — |
| shared logic (timesheet, points, calendar-leave…) | 2,907 | — |

About 12,400 lines of server code and 105 routes, plus the WebSocket event stream.

## Ground rules

- **Same data:** the same SQLite file (`devhub.db`) and schema, the same keychain service names.
  Upgrading loses nothing. The Drizzle migrations become Rust migrations (`rusqlite` + `refinery`),
  starting from the current schema.
- **Step by step, app works the whole time:** each module moves on its own. The web client calls
  `invoke()` for ported modules and HTTP for the rest until the last one moves, then Hono is removed.
- **One router, two transports:** a Rust crate `devhub-core` answers the same requests the Node
  server answers today (`method + path + JSON body`, same JSON shapes, same zod schemas checking
  them in the UI). The app calls it through one Tauri command (`api`) and gets server events through
  Tauri events. While a module is not ported yet, the core forwards its paths to the Node sidecar,
  so the app keeps working at every step.
- **Tests keep running against real code:** a dev-only binary `devhub-testserver` wraps the same core
  in an HTTP server for Playwright (with the fakes). It is never bundled in the app. So the existing
  E2E suite (Chromium + WebKit) keeps testing the real Rust code, not mocks.
- **Business rules move to Rust** (timesheet 8 h/day, points, leave/BD) with the same
  test cases ported first (tests before code).

## Steps

| Step | What | Rough size |
| --- | --- | --- |
| 11.1 | Rust core: DB + migrations, keychain, settings, typed IPC, event channel (replaces WS), logging | 1 week |
| 11.2 | Git (gix + `git` CLI fallback for writes) | 1 week |
| 11.3 | Notion (queue 3 req/s, Retry-After, data sources), Google (OAuth PKCE loopback, syncToken), GitHub device flow | 1.5 weeks |
| 11.4 | Dashboard (timesheet, points, overview, Excel/CSV export) | 1 week |
| 11.5 | API Collection: reqwest runner, environments, import; scripts in QuickJS via `rquickjs` (no fs, limited network, timeout) | 1.5 weeks |
| 11.6 | Claude: slim Node sidecar over stdio JSON-RPC (query, resume/fork, canUseTool, interrupt); deny rules enforced in Rust | 1 week |
| 11.7 | Telegram bot (long polling, pairing, allowlist, approvals, kill switch, audit log) | 1 week |
| 11.8 | Remove Hono, the browser dev mode and web serving; CSP + capabilities tightened per window | 0.5 week |
| 11.9 | Test suites below + Windows run on the user's PC + close Phase 10 leftovers | 1.5 weeks |

Total: about 10 weeks of plan time.

## Tests (must all pass before Phase 11 is done)

**Feature**
- Rust unit + integration tests: every current server test case ported (~2,700 lines), same fixtures.
- UI + behaviour: the existing Playwright suite against `devhub-testserver` (real Rust core, fakes),
  Chromium + WebKit (WebKit = the macOS webview engine).
- Whole-app E2E: WebdriverIO + `tauri-driver` on Windows (the user's PC). macOS has no WebDriver for
  WKWebView, so macOS whole-app runs a scripted smoke checklist plus the mocked-IPC UI tests.

**Security**
- `cargo audit`, `cargo deny` (licences, advisories), `pnpm audit` for the UI + sidecar.
- No listening ports: test that the app opens no TCP listener (except the OAuth loopback while
  signing in, closed after).
- Secrets never leave the keychain: scan the DB, logs, IPC payloads and the UI after a full run.
- Capabilities: each window can only call its own commands (test calls that must be refused).
- CSP without `unsafe-eval`/`unsafe-inline` scripts; checked in a test.
- Path traversal on attachments, repo paths and export paths; symlink tests.

**Pentest (local threat model)**
- Hostile content: XSS corpus in Notion pages, commit messages, API responses, calendar text.
- Hostile collection scripts: escape attempts from QuickJS (fs, process, timers, memory bombs).
- Hostile Telegram updates: unpaired users, forged callback queries, oversized messages.
- Claude: prompts that try `rm -rf`, `git push --force`, reading `.env` (must be denied).
- IPC fuzzing: `proptest` on every command's input.
- Windows: DLL search-order and installer permissions check.

**Performance (budgets, `pnpm perf`)**
- Page switch < 100 ms, Cmd+K < 50 ms, git graph 50k commits first rows < 300 ms + 60 fps scroll,
  200-file diff without freezing, initial JS < 300 KB gzip, cold start < 1 s, idle RAM < 200 MB.
- Before/after numbers recorded against today's build.

## Phase 10 leftovers (folded in)

- Windows keychain + data folders: to be checked on a Windows machine (the keychain code
  changes in 11.1 anyway).
- Signed auto-update: the GitHub repo and Releases exist now; the update key and the updater are not set up yet.
- Full E2E on macOS and Windows: as above.

## Docs to change when approved

- CLAUDE.md: architecture (no Hono, no web), security rule 2 (no local server; IPC + capabilities),
  tests (no browser E2E against a live server).
- PLAN.md architecture section, TASKS.md Phase 11 checklist.

## Risks

- Biggest change since Phase 0; until 11.8 the app carries both paths.
- macOS whole-app automation is limited (no WebDriver for WKWebView).
- Claude Agent SDK still needs Node; the sidecar stays (smaller, only for Claude).
