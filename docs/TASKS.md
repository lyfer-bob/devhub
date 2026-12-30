# DevHub — Task checklist

Work top to bottom. Tick `[x]` when done. A phase is finished only when every "Done when" item passes. Details for each item are in `PLAN.md`; the look of each screen is in `demo.html`.

## Phase 0 · Foundation (2 weeks)

- [x] pnpm + Turborepo monorepo: `apps/web`, `apps/server`, `packages/shared`, `packages/ui`
- [x] Lint, format, typecheck, Vitest, Playwright (Chromium + WebKit) wired into one `pnpm check`
- [x] Design tokens (dark + light) and base components copied from `demo.html` styles; Inter + IBM Plex Sans Thai + JetBrains Mono
- [x] App shell: sidebar (all pages), top bar, Cmd/Ctrl+K palette, toast, theme toggle
- [x] Local server (Hono) on `127.0.0.1`, random per-launch session token, Host/Origin check, WebSocket channel
- [x] Keychain wrapper (`get/set/delete` secret) + SQLite + Drizzle migrations
- [x] Connections page + Setup wizard skeleton (cards for 5 services, state: off / pending / on)
- [x] Spike: compile server as a single binary and run it as a Tauri 2 sidecar on macOS and Windows (replaced by the Rust core in Phase 11)

Done when: `pnpm dev` opens the shell in the browser, every page route exists (placeholder), palette navigates, a secret round-trips through the keychain, server rejects requests without the token, sidecar spike result is written down.

## Phase 1 · Git Viewer (3 weeks)

- [x] Repo picker (folders added by the user)
- [x] `git log --all --topo-order` with custom format, paged 500–1,000 commits
- [x] Lane layout in a Web Worker; canvas/SVG graph, virtualised rows, branch colours, ref labels
- [x] Branch list: local/remote/tags, ahead/behind, last commit date
- [x] Commit detail: files changed, diff split/unified (`@codemirror/merge`), lazy-mounted per file
- [x] Compare two branches/commits; file history; blame
- [x] File watcher on `.git` → auto refresh
- [x] Search by message, author, SHA, path

Done when: a 50k-commit repo scrolls at 60 fps, first rows < 300 ms; a 200-file commit opens without freezing; graph matches `git log --graph` on a test repo.

## Phase 2 · API Collection (4 weeks)

- [x] Collections stored as readable YAML files in a folder (git-friendly)
- [x] Import/export Postman Collection v2.1 + environment; import cURL
- [x] Request editor: method, URL with `{{vars}}`, params, headers, body (JSON/form/multipart/raw)
- [x] Environments: global / collection / environment scopes; secret vars from keychain
- [x] Auth: Bearer, Basic, API key, inherit from folder/collection
- [x] Send through local server (node:http, so timing phases are exact), timing breakdown DNS/connect/TLS/TTFB/download
- [x] Response viewer: pretty JSON/XML/HTML (HTML in sandboxed iframe), headers, cookies, size, search
- [x] History of every request, with Authorization/Cookie masked
- [x] Generate cURL

_Imported Postman scripts are kept for export but not run yet (sandbox comes with scripts later)._

Done when: a real Postman collection imports and every request runs; exported collection re-imports into Postman; no secret appears in history or logs.

## Phase 3 · Claude Workspace (3 weeks)

- [x] Project list (folders) and sessions per project via `listSessions()`; history via `getSessionMessages()`
- [x] Streaming chat over WebSocket using `query()` with streaming input; tool calls as collapsible cards
- [x] New / continue / resume / fork session; rename/tag
- [x] `canUseTool` approval card with diff (reuse Git diff component); Allow / Allow for session / Deny
- [x] Permission mode switch (default / acceptEdits / plan); `interrupt()` button
- [x] Token/cost display per session; agent todo list panel
- [x] Auth: detect local Claude Code login, or API key from keychain (Connections card)

Done when: a session started in terminal Claude Code appears here and can be resumed; an edit cannot happen without approval in default mode.

## Phase 4 · Tasks from Notion (4 weeks)

- [x] Connections: Notion token + database mapping (Tasks, Projects, Leave, OT)
- [x] Data-source queries (API version 2025-09-03+), SQLite cache, request queue honouring `Retry-After`, polling by `last_edited_time`
- [x] Board (drag to change status), Table (sort/filter), Calendar views
- [x] Edit common properties optimistically (status, select, multi-select, person, date, number, checkbox, relation, title)
- [x] Create task, view page content, comments
- [x] "Start this task": create branch `feature/<ID>-<slug>` (since 1.5.0 not in a project with a `CLAUDE.md`, whose own steps decide), open Claude session with task context, set status In progress, link task ↔ branch ↔ session

Done when: board shows cached data instantly, edits appear in Notion, and 429 responses are retried without user-visible errors.

## Phase 5 · Calendar + Home (2 weeks)

- [x] "Sign in with Google": OAuth desktop flow, loopback redirect, PKCE, `calendar.readonly`, refresh token in keychain
- [x] Day / week / list views; `events.list` with `singleEvents=true`, incremental `syncToken`
- [x] Join button opens Meet link in the system browser; notification 5 min before
- [x] Home/Today page: next meeting, tasks in progress, recent sessions, branches pending, today's hours, sprint points
- [x] Top-bar "next meeting" pill

Done when: today's events match Google Calendar, Join opens the right Meet, token refresh works after restart.

## Phase 6 · Dashboard: points + timesheet (3 weeks)

- [x] Activity log: commits per task branch, Claude sessions per task, status changes (stored locally)
- [x] Real work only (user rules 2026-12-30): code committed that day or a changed Notion task text counts for points and timesheet; status changes and Claude sessions do not (`POINTS.md` §5)
- [x] Timesheet engine implementing the exact rules in `CLAUDE.md` (8 h/day, split, weekends, OT, leave, holidays)
- [x] Month calendar heatmap; click a day → records (date, taskId, projectName, projectCode, manHour); manual override
- [x] Monthly summary: total man-hours, work days, leave by type, OT, man-hours per project
- [x] Export Excel/CSV
- [x] Points engine (configurable thresholds), sprint total, per-task table with "why this score", last 5 sprints chart

Done when: unit tests cover every timesheet rule (single task, split, weekend, OT, leave, holiday); a sample month totals correctly; nothing is written back to Notion.

## Phase 8 · Telegram Bot (2 weeks)

- [x] Connections: bot token → pairing code → allowlisted user ID
- [x] Long polling with offset; ignore all non-allowlisted users
- [x] Commands: `/today`, `/tasks`, `/task <id> <status>`, `/hours`, `/git`, `/claude <project> <prompt>`, `/sessions`, `/new`, `/leave`, `/mode`, `/stop`
- [x] Claude progress by editing one message every 2–3 s; replies > 4,096 chars split or sent as file
- [x] Approvals via inline keyboard (`callback_query`), same rules as the app
- [x] Command log page + kill switch; adapter interface for future LINE/Slack

Done when: from a phone you can run a Claude task and approve an edit; a second Telegram account gets no response.

## Phase 9 · Polish + security (2 weeks)

- [x] Command palette indexes pages, tasks, requests, sessions, meetings, commands
- [x] Cross-links task ↔ branch ↔ session ↔ requests shown on every page
- [x] Empty states, onboarding, keyboard shortcuts, reduced motion, WCAG AA contrast
- [x] Security checklist from `CLAUDE.md` reviewed item by item; dependency audit
- [x] Performance budgets measured in CI (fail build when exceeded)

Done when (gate "web complete"): the user works only in DevHub for 2 consecutive weeks.

## Phase 10 · Desktop (3 weeks)

- [x] `apps/desktop` with Tauri 2; server as sidecar; least-privilege capabilities; strict CSP
- [ ] Native keychain on macOS and Windows; app data folders (macOS verified; Windows starts in the `desktop` workflow, not tried on a real PC yet)
- [x] Menu bar/tray with next meeting; native notifications
- [x] ~~Sign + notarize (macOS), code-sign (Windows)~~ — user chose unsigned builds (free), 2026-12-10
- [ ] Signed auto-update (free: Tauri update key + GitHub Releases)
- [x] GitHub sign-in through the gh CLI login + PR/CI status on branches and tasks (2026-12-10)
- [x] Desktop app finds gh / claude / Homebrew tools when started from Finder (login-shell PATH)
- [ ] Full E2E pass on macOS and Windows

Done when (gate v1.0): installers for both OSes install, start in < 1 s, and pass E2E.

## Phase 11 · Desktop-only, Rust core (≈10 weeks, see PHASE11.md)

- [x] 11.1 Rust core: DB + migrations (same file/schema), keychain, settings, `api` command + events, forward unported paths to the Node sidecar, `devhub-testserver` for E2E
- [x] 11.2 Git (git CLI) in Rust
- [x] 11.3 Notion (queue, Retry-After, data sources), Google (OAuth PKCE loopback, syncToken), GitHub (gh CLI login, as before) in Rust
- [x] 11.4 Dashboard (timesheet, points, overview, Excel/CSV) in Rust
- [x] 11.5 API Collection (reqwest runner, environments, import) + scripts in QuickJS (`rquickjs`)
- [x] 11.6 Claude: slim Node sidecar over stdio; deny rules enforced in Rust
- [x] 11.7 Telegram bot in Rust (pairing, allowlist, approvals, kill switch, audit log)
- [x] 11.8 Remove Hono, browser mode and web serving; bundled UI; CSP + capabilities per window
- [ ] 11.9 Feature, security, pentest and performance suites all green; Windows run on the user's PC — macOS part done 2026-12-15 (all suites green); Windows run left for the user's PC

**Done when:** every suite in PHASE11.md passes, the app listens on no port, idle RAM and cold start are at or under budget, and the user's data (DB + keychain) carries over.
