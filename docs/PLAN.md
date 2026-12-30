# DevHub — development plan for an all-in-one developer app

Dec 4, 2026 · @Alex

> **Note:** the plan is kept in step with what ships. The first versions (Phases 0–10) were a local
> web app with a Node server; Phase 11 replaced that with a Rust core inside a desktop app. The
> roadmap at the end and `docs/PHASE11.md` keep that history.

## Overview and goals

DevHub is one app that brings together 6 parts (API client, Git viewer, Claude Code, Tasks, Calendar, Work/Points dashboard) plus a Telegram bot. The estimate is **one full-time developer for about 28–32 weeks** to reach a desktop app on Mac and Windows (with heavy use of Claude Code, probably 30–40% faster).

DevHub is a **desktop app, not a website**: a browser cannot read git repos on disk, cannot run Claude Code, and hits CORS when calling APIs on other domains. A Rust core inside the app does all the heavy work, and the page is only the UI.

Five design principles:

1. **Local-first** — your data and tokens stay on your machine; there is no cloud of ours.
2. **Reading over editing** — Git and Calendar are mainly for viewing; the parts you really edit are API, Tasks and Claude.
3. **Keyboard-first** — Cmd/Ctrl+K opens everything from one place.
4. **Secure by default** — tokens live in the OS keychain, the app opens no listening port, and deny rules plus approvals stand between Claude and your files.
5. **Connected across pages** — the real value of combining the tools is task → branch → Claude session linked together, not just 5 tabs in one window.

## Architecture and tech stack

**React + TypeScript for the UI, a Rust core for everything else, Tauri 2 around both.**

```text
┌──────────────────────────────────────────────────────────────────────┐
│ UI: React + TypeScript + Vite, bundled in the app                    │
│ Home + pages · Command palette (Cmd+K) · Git graph · diff            │
└───────────────────────────────┬──────────────────────────────────────┘
                                │ Tauri IPC: one command (`api`) + events, no port
┌───────────────────────────────▼──────────────────────────────────────┐
│ Core: Rust (`crates/devhub-core`), inside the app process            │
│ API Runner · Git · Claude · Notion Sync · Google Sync                │
│ Timesheet/Point engine · Telegram Bot · Connections                  │
└───────┬──────────────────────┬───────────────────────┬───────────────┘
        ▼                      ▼                       ▼
  On disk: git repos,     Storage: SQLite cache,   External services: Notion, Google,
  ~/.claude/projects      OS keychain              GitHub (gh), Anthropic, Telegram
        ▲
        └─ Claude sidecar: a small Node process for the Claude Agent SDK, over stdio
```

All work that touches disk, network or secrets happens only in the core. The page never holds a real token.

The Timesheet/Point engine and the Telegram Bot are part of the same core and share the same SQLite database. Commands from Telegram go through the same permission rules as the UI.

| Layer | Choice | Why |
| --- | --- | --- |
| UI framework | React 19 + TypeScript + Vite | Largest ecosystem, and Claude Code writes it fluently |
| UI kit / styling | Tailwind CSS + Radix, own components in `packages/ui` | Linear/Vercel look, accessible, every piece is editable |
| Routing + data | TanStack Router + TanStack Query | Cache, background refetch, optimistic updates |
| Long lists | TanStack Virtual | Tens of thousands of commits in git log without stutter |
| State | Zustand | Light and simple |
| Command palette | cmdk | Same standard as Linear/Vercel |
| Code + diff | CodeMirror 6 + @codemirror/merge | Much lighter than Monaco; Replit measured Monaco at \~5 MB of bundle (gzip) ([ref](https://replit.com/blog/codemirror)) |
| Core | Rust, one request router (`method + path + JSON`) | No server to attack, low RAM, fast start |
| Local database | SQLite (`rusqlite`) | Cache for Notion/Calendar, request history |
| Git | git CLI via child process | Same results as real git, fast, no JS library needed |
| Claude | @anthropic-ai/claude-agent-sdk in a Node sidecar | The same engine Claude Code uses; the SDK is TypeScript/Python only |
| Desktop | Tauri 2 | Much smaller and lighter on RAM than Electron |
| Monorepo / test | pnpm + Turborepo + Cargo · `cargo test`, Vitest, Playwright | Clear package split, E2E testing |

**Why Tauri, not Electron:** 2026 figures put a Tauri installer at about 3–10 MB versus 120–200 MB for Electron, and idle RAM at about 40–80 MB versus 150–400 MB ([tech-insider](https://tech-insider.org/tauri-vs-electron-desktop-app-framework-2026/)). Tauri also has a capabilities system that controls permissions per window ([Tauri docs](https://v2.tauri.app/security/capabilities/)). The trade-off is that Tauri uses the system WebView (WKWebView on Mac, WebView2 on Windows), so the look must be tested on both.

## Page 1: API Collection (replaces Postman)

The best model is [Bruno](https://github.com/usebruno/bruno): collections are stored as text files in a folder, no account, no cloud sync, and they can be committed to git. We use the same idea but store readable YAML, and import/export the Postman format.

**Layout:** left = collection tree + history · centre = request editor (multiple tabs) · right/bottom = response · top right = environment picker

| Feature | MVP | Later |
| --- | --- | --- |
| Import / Export | Postman Collection v2.1, Postman environment, OpenAPI 3, cURL | Insomnia, HAR |
| Request | GET/POST/PUT/PATCH/DELETE, query params, headers, body (JSON, form, multipart, raw) | GraphQL, WebSocket, SSE, gRPC |
| Environment | `{{baseUrl}}` variables at global / collection / environment level, highlight unresolved variables, secret variables kept in the keychain | — |
| Auth | Bearer, Basic, API Key, inherited from folder/collection | OAuth 2.0 (auth code + PKCE, client credentials) with automatic refresh |
| Response | Pretty JSON/XML/HTML, headers, cookies, status, size, time | JSONPath filter, compare two responses |
| Network | Timeline: DNS → connect → TLS → TTFB → download | Proxy, disable SSL verification for dev, client certs |
| Script | Pre-request / test scripts (JS in a sandbox) | Collection runner |
| Other | History of every request, search, duplicate, generate cURL | Code snippets (fetch, axios, Go), mock server |

**Why send requests from the core:** sending straight from the page hits CORS and cannot measure DNS/TLS timing. The core sends the request and returns the result + timing.

**Watch out:** imported Postman scripts (`pm.*`) must run in a separate sandbox (e.g. QuickJS in a worker). Never `eval` them directly, because a collection received from someone else may contain harmful code.

## Page 2: Git Viewer (replaces SourceTree)

Apart from cloning a repo, this page is read-only in the first version, because commit/push/merge already happen through Claude Code. The main work is a good-looking graph and a readable diff.

**3-pane layout (like Fork/GitKraken):** left = repos, local/remote branches, tags · centre = commit graph + message + author + time · right = commit details, changed files and diff

| Feature | Details |
| --- | --- |
| Add a repo | A folder on this computer, or **Clone from URL** (https or SSH) into a chosen folder: progress, Stop, one at a time. Uses the sign-in of the user's own git or GitHub CLI; an address with a password or token in it is refused |
| Commit graph | Coloured lines per branch, merges as curves, branch/tag labels on commits, filter to all branches or selected ones |
| Branches | Local/remote list, ahead/behind versus upstream, last commit date, hide old branches |
| Code of each commit | File list + side-by-side or unified diff, syntax highlighting, ignore whitespace |
| Compare | Pick 2 commits / 2 branches (e.g. `feature/x` vs `main`) to see the differing commits and the combined diff |
| Browse files | File tree at any commit, file history, blame |
| Search | By commit message, author, SHA, path |
| Auto-refresh | Watch `.git` with a file watcher; when Claude Code makes a new commit the graph updates itself |
| PR/CI status | From GitHub, next to branches and commits |
| Later | Fetch, checkout, create branch buttons |

**Drawing the graph:** read `git log --all --topo-order` (without DevHub's own undo points under `refs/devhub`) with an explicit format (SHA, parents, refs, author, date, subject) 500–1,000 commits at a time, compute lanes in a Web Worker with the active-lanes algorithm used by gitk/GitKraken ([algorithm explanation](https://pvigier.github.io/2019/05/06/commit-graph-drawing-algorithms.html)), then draw only the visible rows on a canvas (virtualised). Do not use gitgraph.js: its main repo is archived and it was designed for illustrations in articles, not real repos ([gitgraph.js](https://github.com/nicoespeon/gitgraph.js)).

**Diff:** use `@codemirror/merge`, which has both split and unified views ([ref](https://github.com/codemirror/merge)), but create editors only for files scrolled into view (lazy mount); otherwise a commit touching a hundred-plus files freezes the app ([a real example of the problem](https://github.com/omartelo/lich/pull/93)). Very large files show "Large file — click to load".

## Page 3: Claude Code Workspace

Built on the [Claude Agent SDK](https://code.claude.com/docs/en/agent-sdk/sessions), the same engine as Claude Code, which stores sessions in `~/.claude/projects/<encoded folder>/*.jsonl`. This means **sessions started from Claude Code in the terminal show up in this app too, and vice versa**; there is no need to build our own session system.

**Layout:** left = project list (added folders) and that project's sessions · centre = streaming chat · right = files Claude changed (diff) and the agent's todo list

| Feature | SDK API used |
| --- | --- |
| Pick a project | Set `cwd` to the project folder (must match, or resume cannot find the session) |
| Session list + history | `listSessions()` and `getSessionMessages()` |
| Short session list | Sessions of finished or locked tasks, and all but the 8 newest others, fold into two groups; open and running ones stay. Nothing is deleted (`groupSessions`) |
| Questions as buttons | A few lines added to the `claude_code` system prompt: ask with `AskUserQuestion`, the recommended option first |
| Continue / branch off | Options `continue` (latest), `resume` (by ID), `fork` (new session from an existing one) |
| Keep typing prompts | Streaming input (prompts sent as an async iterable) |
| Stop mid-run | `interrupt()` |
| Running bar: commands and background tasks with elapsed time and Stop, also after the turn ends | `background_tasks_changed` and `task_started` messages, `stopTask()` |
| Model and effort picker in the composer: the models this Claude Code login has, and the one in use | `supportedModels()`, `setModel()`, `applyFlagSettings({ effortLevel })` |
| Claude Code kept up to date: `claude update` 15 s after DevHub starts and once a day while it is open, never while a turn runs; version, result, Update now and an off switch on the Claude card | `claude/update.rs`, setting `claudeUpdate` |
| Find in the open session (Cmd/Ctrl+F): count, next, previous; also finds older rows not on the page yet and text inside closed tool cards | DOM ranges + CSS Custom Highlight API |
| Attach files (paste, drop, pick) | Copies in `<data folder>/attachments/<id>/`, kept 30 days; images go in the message, all files by path (`additionalDirectories`) |
| Suggested next prompt as the placeholder, Tab takes it | `promptSuggestions: true` → `prompt_suggestion` after the result |
| Answers rendered as markdown; links open (web, project files, Notion tasks) | React elements only, never HTML; `claude/open.rs` decides what opening a file does |
| Unsent text kept per session | UI store; text that looks like a secret stays in memory only |
| Ask before editing files / running commands | `canUseTool` callback shows an Allow / Deny box with the diff to be applied |
| Switch modes | `setPermissionMode()`: auto (the default) ↔ default ↔ acceptEdits ↔ plan |
| Name / tag sessions | The SDK's session management functions (e.g. rename/tag) |
| Cost | Show tokens from every result message; the cost is the total in the latest one, which already covers the whole session |

References: [Sessions](https://code.claude.com/docs/en/agent-sdk/sessions), [Permissions](https://code.claude.com/docs/en/agent-sdk/permissions), [User input / approvals](https://code.claude.com/docs/en/agent-sdk/user-input)

**Rendering:** tool calls in a row are one quiet line that says what was done ("Edited 7 files, ran 4 commands +376 −34 ›", with what failed, was denied or is running now, and the Undo of the newest git command); a click opens the list of cards (Read, Edit, Bash), one more click a card. Questions from Claude keep their own card; Edit diffs use the same component as the Git page. Messages stream to the page one event at a time.

**Watch out:** `bypassPermissions` and `dontAsk` are never offered, because the SDK then approves every tool without calling `canUseTool` at all ([docs](https://code.claude.com/docs/en/agent-sdk/permissions)). `auto` lets Claude Code's classifier approve routine calls and asks when unsure; DevHub's deny rules run first in every mode.

## Page 4: Task Management (Notion)

This page reads and edits tasks in your existing Notion database through the Notion API. The hardest part is an editor that "does everything Notion does", which is as big as a whole app, so we split it into 2 levels.

**Level 1 (MVP, covers \~90% of daily work)**

- Report page (Dashboard): task counts by status, my tasks, due soon / overdue, sprint points
- Board view (Kanban, drag to change status), Table (sort/filter), Calendar (by due date)
- **Person filter** in the top bar (Home, Tasks, Dashboard): one person for every page, or another one on a single page; remembered. Names come from the mapped Assignee property. It takes the place of an Assignee condition in the saved filter
- Edit all commonly used property types: status, select, multi-select, person, date, number, checkbox, relation, title
- Create new tasks, view task page content, comment
- Pictures of a page open over the whole window: all of the picture first, whatever its shape; a click, **+** / **−** or the keys enlarge it, then scroll or drag. Esc closes the picture, not the task. The same viewer shows pictures attached to a Claude message
- "Start this task" button (see the suggestions section)

**Level 2 (after MVP)**

- Edit page content as blocks (heading, list, to-do, code, image) with an editor such as BlockNote, converted to Notion blocks
- Saved views, complex filters, multiple databases

**Technical facts the design must handle**

- Since API version 2025-09-03 Notion separates a "database" (the container) from a "data source" (the actual table) and moved queries to `/v1/data_sources/{id}/query` ([upgrade guide](https://developers.notion.com/guides/get-started/upgrade-guide-2025-09-03)). The latest version is now 2026-03-11 ([reference](https://developers.notion.com/reference/query-a-data-source)). The core has its own small client (`notion/client.rs`).
- Rate limit: data source queries are limited to about 3 requests/second per connection, with an overall per-workspace limit as well; going over returns HTTP 429 with `Retry-After` ([request limits](https://developers.notion.com/reference/request-limits)).
- So we must **cache in SQLite**: show from cache immediately, then sync in the background only the pages whose `last_edited_time` changed; edit optimistically (the UI changes first and rolls back if the API fails); and keep a request queue that waits per `Retry-After`.
- Notion webhooks need a public URL, which a local app cannot receive directly, so poll every 30–60 seconds while this page is open.
- Use your internal integration token; the database must be shared with that integration in Notion first.

## Page 5: Google Calendar / Meet

This page is read-only and is the smallest one (about 1 week). It pulls the schedule from the Google Calendar API and has a button to open Google Meet in the browser.

- **Views:** today (hourly timeline), week, next 7 days list, plus "Next meeting in 12 min" in the top bar of every page
- **Shown:** title, time, attendees and their responses, description, attachments, Join button
- **Meet link:** read from the event's `hangoutLink` or `conferenceData.entryPoints` ([Events reference](https://developers.google.com/workspace/calendar/api/v3/reference/events)) and open it in the system's default browser
- **Notifications:** system notification 5 minutes before a meeting (desktop)
- **Fetching:** `events.list` with `singleEvents=true` over ±14 days, cached in SQLite, with `syncToken` to fetch only changes

**Google sign-in:** unlike the other tokens, Google does not give a permanent token like Notion does. It needs the desktop-app OAuth flow: open the system browser, receive the callback on loopback `http://127.0.0.1:<port>`, and always use PKCE because a desktop app cannot keep a client secret ([Google: OAuth for desktop apps](https://developers.google.com/identity/protocols/oauth2/native-app), [RFC 8252](https://www.rfc-editor.org/rfc/rfc8252)). Request only the `calendar.readonly` scope and store the refresh token in the OS keychain.

One-time setup: create an OAuth client of type "Desktop app" in Google Cloud Console. With a company Workspace account, an admin may need to allow the app.

## Page 6: Work, Points and Man-hour dashboard

This page pulls tasks from Notion to compute points and man-hours, and **only displays them; nothing is written back to Notion**. It has 2 main parts: sprint points and the monthly timesheet.

### 6.1 Sprint points

Shows: total points for the current sprint, points per task, split by status and project, and a chart compared with previous sprints.

The person filter (top bar) decides whose points these are; everything on the page, the summary for the lead included, is worked out again for that person. Rules: `docs/POINTS.md`, section 7.

Formula (user decision 2026-12-18, replacing the earlier Fibonacci formula):

1. **A day's points**: a full working day (Mon–Fri) = **2 points**, half-day leave = 1, Break Down / leave / holidays / Saturday–Sunday = 0, and reported OT = hours ÷ 4 on top. Without OT a day never adds up to more than 2 points.
2. **Split between tasks** by that day's hours × difficulty (1–5 from a mapped Notion property; if missing, estimated from commits and Claude sessions; with no data at all, 3), in steps of 0.25, and every task worked that day gets at least 0.25.
3. **A sprint's achievable points** = the sum of its days per rule 1, normally 10 days × 2 − 2 (Break Down, the first day) = 18. **The current sprint shows only its days up to today** (user decision 2026-12-24): Break Down on Monday and today is Thursday → 3 man-days × 2 = 6 points, shown as `6 / 18`. Example sprint 103: 3 days of leave (one of them on the Break Down day) and 2 holidays → 5 days left × 2 = **10 points**.

Example: on one day, A for 5 h at difficulty 3 and B for 3 h at difficulty 3 → weights 15 : 9 → A 1.25 + B 0.75 = 2 points. Every task has a "Why this many?" button that shows the source day by day. The points per day (`dayPoints`) are configurable.

### 6.2 Monthly timesheet

Rules as given:

1. Monday–Friday add up to **exactly 8 h per day**. With a single task it counts as 8 h even if less was worked; with several tasks the 8 h are split between them, by their sprint points.
2. Saturday–Sunday are 0 h except days with OT.
3. Leave days and company holidays are 0 h and show the leave type from Notion (Annual leave, Sick leave, Company holiday, etc.).

**How to know which task was worked on which day:** use the task's date range in Notion (start to finish, or the period it was In progress) together with the activity the app sees that day, such as commits on the task's branch, the task's Claude sessions and status changes. The sprint points are worked out from that activity, and **the hours follow the points** (user decision 2026-12-26; `docs/POINTS.md`, section 8): 2 points = 8 h, a task with 2 points gets a whole day alone, and only tasks with points are listed. The total is exactly 8; allow manual edits in the app (a task is found by typing part of its ID, title or project; stored locally, Notion untouched).

One record:

| Date | Task ID | Project name | Project code | Man-hour |
| --- | --- | --- | --- | --- |
| 2026-12-01 | DEV-142 | Sample project A | PRJ-A | 8 |
| 2026-12-02 | DEV-142 | Sample project A | PRJ-A | 5 |
| 2026-12-02 | DEV-150 | Sample project B | PRJ-B | 3 |
| 2026-12-03 | — (Annual leave) | — | — | 0 |

(The table shows the format only; it is not real data.)

Month-end summary: total man-hours, working days, leave days by type, OT hours, man-hours by project (bar chart) and a heatmap calendar of the whole month. For example, December 2026 has 23 weekdays, so at most 184 h before leave and holidays. An export button produces Excel/CSV for submitting the timesheet.

**Data needed in Notion:** a Tasks database (Task ID, status, dates, sprint, relation to project), a Projects database (name, code), a Leave database (date, type, half day or not) and an OT log.

## Telegram Bot (control from your phone)

The core runs the bot itself, receiving messages with long polling (`getUpdates`), which works on a local machine without a public URL; webhooks would need a public HTTPS URL ([Telegram Bot API](https://core.telegram.org/bots/api), [Bot FAQ](https://core.telegram.org/bots/faq)). **Limitation:** the computer must be on and the app running for the bot to answer.

| Command | What it does |
| --- | --- |
| `/today` | Today's meetings + tasks in progress |
| `/tasks` | Tasks in progress (the filter of the Tasks page counts); tap one, then its new status. **All tasks** shows the others the filter lets through, eight at a time |
| `/task DEV-142 done` | Change a status in one line. The number alone (`142`) will do; a missing or unclear status comes as buttons |
| `/hours` | This month's man-hours + sprint points |
| `/git`, `/git api` | Tap a repo: current branch, latest commit, ahead/behind |
| `/sessions` | Choose the Claude session to talk to, with buttons |
| `/new` | Start a new session (tap the project) |
| `/leave` (or `/cancel`) | Leave the chosen session |
| `/claude <project> <prompt>` | New session and first message in one line. If the project is not clear, a tap says which one; it never starts in a guessed one |
| `/mode`, `/mode auto` | Choose how freely Claude works from the phone |
| `/stop` | Stop Claude (also a button under the progress message) |
| `/help` | All commands |

**Sprint points summary** (2026-12-24): switched on on the Telegram page (off at first), the bot sends the user their own points, the text of "Points summary for your lead", at 17:00 (or another time) on the last day of the sprint they work; holidays and leave move it to the day before. If the computer was off or asleep then, it goes out as soon as DevHub runs again, once per sprint. **Send now** sends the points so far. It needs to know who the user is (**This is me**) and never sends anybody else's points.

**Daily report** (2026-12-24): switched on on the Telegram page (off at first), the bot sends the user what they did, ready to pass on to their lead, at 17:00 (or another time) on every day they work (Break Down days too; holidays, leave and weekends are skipped). Per task: ID, title, status, what was done, the problem and the solution, in plain words, in Thai or English. **Only tasks with real coding are in it** (user rule 2026-12-24): a commit that changes code, or a code file Claude edited, **in the work hours** of that day (08:30–17:00, set on the same card). A task that only got a new status, a document or notes is not reported, and neither is a task in a locked status (below). What was done outside those hours, or on a day off, is left out too (that work is not man-hours), except **overtime that names a task**: a row of the Notion OT database linked to a task, or hours typed for a task on a weekend in the timesheet. Overtime done after the report went out comes with the next report, with its date and hours; what a report already named is not repeated. The hours only concern this report: the timesheet and the points still weigh a day's tasks by all of its activity. DevHub writes the ID, title and status; Claude (Sonnet, the user's own login) writes the rest from the task's Notion page, its comments and the commit messages, each as a heading with a few short points under it (what was changed; what went wrong, why, and what it did to users; how the fix works), with the usual technical words explained in brackets. Claude uses only what they say: with no problem or solution in them, that heading is left out. Test results, wording edits, clean-up and other work outside the scope of the task stay out. If Claude cannot answer, the commit messages go out instead. If the computer was off, the last working day is sent once when DevHub runs again. **Send now** sends the day so far. After the computer slept, the report is written once it has been awake for 45 seconds (short wake-ups in sleep are too short for Claude). If Claude fails, it is asked again, three times in all; only then the commit messages go out in its place.

**Tasks only the lead changes** (user rule 2026-12-24): `DEVHUB_LOCKED_STATUSES` in the settings file names statuses such as Ready to Deploy. DevHub changes nothing on a task in one of them (no status, property, comment or **Start this task**) and moves no task into one; the Tasks page shows them read-only. The status is read from Notion right before each write, and if that fails nothing is written. Claude in DevHub is held to the same rule in every permission mode: the guard looks up the pages and blocks that a call of a Notion tool (or a command naming `api.notion.com`) would change. A script that hides the address or the id is not recognised.

**Easy to use** (user request 2026-12-26): nothing has to be typed exactly. `/session`, `/repo`, `/project` and the like work too, a mistyped command gets a hint that can be tapped, an unknown mode shows the choices, and a message that waits for a pick is quoted above the buttons. Statuses of `DEVHUB_LOCKED_STATUSES` are never offered, and a task in one has no button.

Working with Claude:

- **Choose once, then just type** (user request 2026-12-25). The session is picked with buttons (latest sessions of all projects, or one project's, six at a time; ⏳ at work, ❓ waits for an answer) and remembered, also after a restart. Every message without `/` goes to it. A message typed before a session was picked waits for the pick (10 minutes at most) and is then sent. No session ids. **Cancel** closes the menu and changes nothing (a waiting message is dropped); **Leave session** or `/leave` forgets the choice, so the next message asks again. Work Claude has in hand goes on, and its answer still comes (user request 2026-12-26).
- **Runs from the phone start in the `auto` mode** (user decision 2026-12-25: nobody can sit there and allow every command), and the user can choose another one: `/mode` shows Auto, Ask first (`default`), Accept edits and Plan only as buttons, `/mode auto` sets it at once. The choice is remembered until the bot is unpaired and also holds for a session another mode was used in before. `bypassPermissions` and `dontAsk` do not exist here either. DevHub's deny rules, the lock on the lead's tasks, the brake on MCP bursts and the folder question hold in every mode.
- When an approval is needed, the card has **Allow**, **Deny** and **Allow all in this session**. "Allow all" lasts until that session is closed in DevHub, DevHub restarts or the bot is turned off; it never covers dangerous commands, ones DevHub cannot read, MCP bursts or questions, and everything it lets through is in the command log.
- **Claude's questions are answered by tapping**, like on DevHub's card: one question at a time with every option explained, several picks where allowed, own words, back, then the summary with **Send answer**, **Change an answer** (then: which one) and **Skip**. A single question with one choice is answered by the tap itself.
- A session picked while it is at work in the app is followed on the phone, with its open question or approval. Once the user types in the app again, the phone stays quiet.
- The answer comes as a message of its own (editing a message makes no sound on the phone).
- Claude's Markdown is shown the Telegram way (`telegram/rich.rs`): bold, italic, code, quotes and web links as message entities, never as markup for Telegram to parse; tables become lists. Secrets are looked for in the finished text; a message that Telegram refuses because of its looks is sent again as plain text.
- While Claude works, the bot edits the same message every 2–3 seconds to show progress instead of sending a flood of new messages.
- Telegram messages are limited to 4,096 characters ([ref](https://sleekflow.io/blog/telegram-api)); longer answers are split or sent as a .md file.

Bot security:

- Reply only to the allowed Telegram user ID (you alone); messages from anyone else are dropped without a reply.
- A message that starts or changes something (`/claude`, `/task`, a message to Claude) and arrives more than 10 minutes late, because the computer was off, is not acted on; the bot says so.
- Setup uses a 6-digit pairing code shown in the app, sent to the bot to prove it is you.
- The bot token is stored in the OS keychain; if it leaks, revoke it at @BotFather.
- Chats with the bot are not end-to-end encrypted and pass through Telegram's servers, so never send secrets or `.env` contents, and mask tokens found in output.
- Dangerous commands (push, deleting files) need a second confirmation; every bot command is logged, and the app has a button to turn the bot off at once.

Designed as an adapter, so LINE, Slack or Discord can be added later without changing the core.

## Connections page (all accounts and tokens)

All connections are on one page. Each service is a card with a status (connected / connecting / not connected), a test button, and a disconnect button that removes the token from the keychain immediately. At the top a progress bar shows "X of 5 connected", and the sidebar always shows X/5.

The sidebar also shows the version of the running app under its name. Only the installers of a published release show the plain number; a build made on your own machine says `1.3.0 (pre-release)`.

| Service | How it connects | What the user does |
| --- | --- | --- |
| Google Calendar & Meet | Sign in with Google button · OAuth 2.0 + PKCE, result received on 127.0.0.1 | Pick an account and allow in the browser; only `calendar.readonly` is requested |
| GitHub | The GitHub CLI login already on the machine (`gh auth token`) | Run `gh auth login` once; DevHub stores no GitHub token |
| Claude | No Sign in with Claude button (Anthropic's terms do not allow it) | Use the Claude Code login already on the machine, or paste an API key from the Claude Console |
| Notion | Paste an internal integration token | Paste the token, then pick 4 databases: Tasks, Projects, Leave, OT |
| Telegram | Paste a bot token + pairing code | Paste the token from @BotFather, then send the 6-digit code to the bot to verify |

**First use:** a page whose service is not connected shows one button to the next step (Connections, or Tasks for the timesheet and dashboard), Home offers **Set up DevHub** until Notion or Google is connected, and folders (git repo, Claude project, API collection) are chosen in the system's folder window, with pasting a path as the alternative.

**Setup wizard:** opened from the Connections page or the command palette, never by itself (2026-12-23). It walks through the services in 5 steps (Notion → Google → GitHub → Claude → Telegram) using the same cards as the Connections page. Any service can be skipped and connected later.

**What the developer must prepare:** an OAuth client of type Desktop app in Google Cloud Console. GitHub needs nothing: it reuses the `gh` CLI login.

**Watch out:** if the Google OAuth app is External in Testing status, you must sign in again every 7 days. With a company Workspace account, set it to Internal.

## Design system and visual quality

Linear is the main model: dark by default, dense information, a single accent colour, and everything doable from the keyboard ([Linear design breakdown](https://www.buildmvpfast.com/blog/linear-aesthetic-tokens-density-keyboard-first-ux-2026), [Linear: keyboard-first](https://linear.app/features/level-up)).

| Topic | Approach | Inspired by |
| --- | --- | --- |
| Colour | 3 core design tokens (base, accent, contrast) from which all colours are derived; dark/light from day one | Linear |
| Type | The system's own fonts for UI, Thai and code; one scale: 11, 12, 13 (body), 14, 16, 20, 26 px (`--fs-*` in `tokens.css`) | Linear, Vercel |
| Status colours | The same colours across the app: HTTP 2xx/4xx/5xx, task status, branch colours | Postman, Fork |
| Navigation | Sidebar with all 10 pages in 4 groups + Cmd/Ctrl+K + shortcuts G→A (API), G→G (Git) | Linear, Raycast |
| Layout | Resizable panes that remember their size, multiple open tabs | VS Code, Fork |
| Motion | 120–200 ms, no animation on keyboard actions, respect `prefers-reduced-motion` | Linear |
| Empty/loading states | Skeletons only when there is no cache; normally show from cache immediately | Linear (optimistic UI) |
| Accessibility | WCAG AA contrast, clearly visible focus ring, Radix for screen reader support | Radix |

Reference apps worth opening while designing: Linear (tasks, palette), Raycast (speed and shortcuts), Fork and GitKraken (git graph), Bruno and Hoppscotch (API client), Warp (chat + command UI), Notion Calendar (schedule). Make mockups of every page in the first week before writing real code.

### Making it beautiful, modern and pleasant to use

1. **Design before code** — mock up every page (all 10) in both dark and light themes, then lock the design tokens before Phase 1.
2. **Card-based dashboard** — key numbers large at the top (sprint points, this month's man-hours, leave days), followed by charts and tables. All charts in the app share one palette and typeface.
3. **Micro-interactions** — hover shows details, dragged cards settle smoothly into place, short toasts for results.
4. **Empty states and onboarding** — empty pages have an icon and a next step; the Connections page has a 5-step wizard, one step per service.
5. **Thai text looks right** — slightly taller line-height than for English so upper and lower vowels are not clipped; numbers use tabular figures so they line up.
6. **A desktop app that feels native** — closes to the menu bar/tray, a tray item showing the next meeting, system notifications.

## Security

This app holds tokens for git, Notion and Google and runs an AI that can edit files. The biggest risk is therefore not an outsider breaking into the server but **hostile content the app shows or runs** (a collection, a repo, a Notion page) and **Claude being talked into something harmful**.

| Threat | Mitigation |
| --- | --- |
| Tokens leaking from disk | Store them in the OS keychain (macOS Keychain, Windows Credential Manager) via the `keyring` library; never in localStorage, .env or SQLite |
| Other websites or programs calling the app (CSRF, DNS rebinding) | No listening port: the UI talks to the core over Tauri IPC only. The Google sign-in loopback listens on 127.0.0.1 only while signing in |
| Tokens showing in the UI/logs | The UI only gets "present / absent", never the real value; mask Authorization/Cookie headers in history and logs |
| Scripts in imported collections | Run in a sandbox (QuickJS/worker): no fs, limited network, timeout |
| Claude doing more than asked | Deny rules that run first in every mode; permission mode `auto` (asks when unsure) or `default` (asks before Bash/Edit); an undo point before git commands that change the repo. Denied: `rm -rf`, `git push --force`, reading `.env` |
| XSS from external content (response HTML, Notion, commit messages) | Show response HTML in a `sandbox` iframe, sanitise markdown, strict CSP (no `unsafe-eval`) |
| Tampered desktop app | Tauri capabilities grant only what is used ([docs](https://v2.tauri.app/security/capabilities/)), one `api` command and event listening. Builds are unsigned for now; signing and a signed updater are open |
| Vulnerable dependencies | Lockfile, `pnpm audit`, `cargo audit` and `cargo deny` in CI, keep the dependency count low |

For the new parts: the Telegram bot answers only the paired user ID, requires pairing before use, and never sends secrets over chat (details in the Telegram Bot section).

Before each release, go through `docs/SECURITY.md` (see `docs/RELEASING.md`).

## Performance

Set the numbers from day one and measure them with `pnpm perf` before every version (CI checks the bundle size; the **macOS checks** workflow runs the rest by hand). The numbers below are our own targets (not measured values).

| Metric | Target |
| --- | --- |
| Desktop app launch until usable | Under 1 second |
| Page switch | Under 100 ms (shown from cache) |
| Opening Cmd+K and search results | Under 50 ms |
| Git graph of a 50,000-commit repo | First rows in 300 ms, 60 fps scroll |
| Opening the diff of a 200-file commit | No freeze, editors created only for what is visible |
| Idle RAM (desktop) | Under 200 MB including the sidecar |
| JS loaded at startup | Under 300 KB gzip (other pages in separate chunks) |

Techniques:

1. **Split chunks per page** — CodeMirror, the git graph and the Notion editor load when their page is opened.
2. **Heavy work off the main thread** — lane computation, diff parsing and highlighting in Web Workers.
3. **Never draw a whole long list** — commits and history are virtualised; the task board draws 100 cards per column at a time and the table 500 rows.
4. **Cache-first** — SQLite + TanStack Query show old data immediately and update in the background.
5. **Stream instead of waiting** — Claude, git log and large responses are sent in chunks.
6. **Pause work that is not visible** — Notion/Calendar polling and the file watcher slow down when the window is not in front.
7. **Measure for real** — `pnpm perf` (Playwright) measures page-open times and fails when a budget is exceeded; the build fails when the bundle is too big.

## Roadmap and effort

About **30 weeks for one full-time developer** (working 2–3 h a day outside work, multiply by about 2.5). Start with Git because it is read-only, low risk, useful early, and produces the diff component the Claude page needs.

| Phase | Work | Duration | Weeks |
| --- | --- | --- | --- |
| 0 | Foundations: monorepo, design tokens + mockups of every page, local server + token, keychain, Tauri sidecar spike | 2 weeks | 1–2 |
| 1 | Git Viewer: graph, branches, compare, diff (CodeMirror) | 3 weeks | 3–5 |
| 2 | API Collection: request/response, environments, auth, Postman import/export, network timing | 4 weeks | 6–9 |
| 3 | Claude Workspace: project picker, streaming chat, session list/resume/fork, tool approval box | 3 weeks | 10–12 |
| 4 | Tasks (Notion): dashboard, board/table/calendar, property editing, cache + sync, rate limit | 4 weeks | 13–16 |
| 5 | Calendar + Home: OAuth + PKCE, today/week schedule, Join Meet, Today page | 2 weeks | 17–18 |
| 6 | Points dashboard + Timesheet: point formula, 8 h/day man-hour split, leave + OT, Excel export | 3 weeks | 19–21 |
| 8 | Telegram Bot: long polling, pairing + allowlist, Claude runs + approval buttons, task/hours commands | 2 weeks | 24–25 |
| 9 | Polish + security: Cmd+K, task → branch → session links, security review, performance budget | 2 weeks | 26–27 |
| ◆ | **Gate: web complete** — used daily for 2 weeks in a row without opening the old apps | | ~27 |
| 10 | Desktop (Tauri): sidecar, native keychain, sign + notarize, auto-update, Mac + Windows testing | 3 weeks | 28–30 |
| ◆ | **Gate: v1.0 desktop** | | ~30 |

Phase 7 was a page that is no longer part of DevHub. The Connections page (all 5 services + setup wizard) is scaffolded in Phase 0, and each service's card is filled in during the phase that uses it.

The numbers are estimates from the MVP feature size and exclude a full Notion-style editor (another 4–6 weeks). If Claude Code writes most of the code, Phases 1–8 should shrink the most; Phases 0, 9 and 10 need more human decisions and testing.

## Gaps, suggestions and risks

**Missing from the original plan but needed**

- **Home / Today page** — a start page with today's meetings, tasks in progress, open branches and recent Claude sessions (the 6th page)
- **Settings + Secrets** — manage all tokens, test connections, pick projects/repos/databases
- **Global command palette** — search requests, commits, tasks, sessions and meetings from one place
- **Settings backup** — export/import config (without secrets) for moving to a new machine

**Features that make combining the apps worthwhile (strongly recommended)**

- **"Start this task"** — from a Notion task → set the status to In progress → open a new Claude session with a short message (ID, title, link, due), the page attached as a file. A project with a `CLAUDE.md` decides the steps itself, the branch name and base too, so DevHub makes no branch there; in any other git folder it first makes `feature/<ID>-<slug>`. A task that has a session shows **Continue this task** and goes on in it; a new session is a second click. The message also asks Claude to prove the work before calling it done: make a bug happen first and show it is gone, run every check of the project, capture what is on a screen, and say what is not tested
- **Link things together** — record which task goes with which branch / session / request collection and show cross-page links
- **Claude helping on other pages** — explain a commit's diff, summarise a branch before merging, create requests from OpenAPI
- **PR and CI status** from GitHub/GitLab on the Git page
- **Terminal panel** (xterm.js + node-pty) for short commands

**Risks**

| Risk | Impact | Mitigation |
| --- | --- | --- |
| "Everything Notion does" is too big | The Tasks page takes longer than the rest of the app | Do Level 1 first, plus an "Open in Notion" button for the rest |
| Notion / Agent SDK change their APIs | Features break | Separate adapter layer, pinned versions, tests against the real APIs |
| WebViews differ between Mac and Windows | Broken looks | Playwright tests on WebKit and Chromium from the web phase |
| Packaging the Node sidecar in Tauri is hard | Desktop delayed | Spike in Phase 0, Electron as the fallback |
| Scope creep in a personal project | No page ever finishes | Ship one page at a time for own use; use it daily before starting the next page |

**Questions decided before starting** (answers: GitHub; one Notion database per kind, mapped in Connections; the Claude Code login or an API key; a single user; any Google account; half-day leave = 4 h, OT uncapped)

- [x] GitHub, GitLab or Bitbucket (affects PR/CI)
- [x] Are tasks in one Notion database or several, and what properties do they have
- [x] Does Claude use an API key or the account logged in to Claude Code (check the Agent SDK terms of use)
- [x] Single user or a team (a team needs collection sync via git)
- [x] Is Google a personal account or a company Workspace

* [x] Are there Notion databases for Projects (name, code), Leave and OT yet, and what properties does each have
* [x] Do Notion tasks have a difficulty property (e.g. Complexity), or should the app estimate it entirely
* [x] Does half-day leave count as 4 h, and is OT counted by actual hours with no 8 h cap

## References

- [Tauri vs Electron 2026 — tech-insider](https://tech-insider.org/tauri-vs-electron-desktop-app-framework-2026/)
- [Tauri 2: Capabilities](https://v2.tauri.app/security/capabilities/)
- [Bruno API client (GitHub)](https://github.com/usebruno/bruno)
- [Claude Agent SDK: Sessions](https://code.claude.com/docs/en/agent-sdk/sessions)
- [Claude Agent SDK: Permissions](https://code.claude.com/docs/en/agent-sdk/permissions)
- [Claude Agent SDK: User input / approvals](https://code.claude.com/docs/en/agent-sdk/user-input)
- [Notion: Upgrade guide 2025-09-03](https://developers.notion.com/guides/get-started/upgrade-guide-2025-09-03)
- [Notion: Query a data source](https://developers.notion.com/reference/query-a-data-source)
- [Notion: Request limits](https://developers.notion.com/reference/request-limits)
- [Google Calendar API: Events](https://developers.google.com/workspace/calendar/api/v3/reference/events)
- [Google: OAuth 2.0 for desktop apps](https://developers.google.com/identity/protocols/oauth2/native-app)
- [RFC 8252: OAuth 2.0 for Native Apps](https://www.rfc-editor.org/rfc/rfc8252)
- [Commit graph drawing algorithms — pvigier](https://pvigier.github.io/2019/05/06/commit-graph-drawing-algorithms.html)
- [@codemirror/merge](https://github.com/codemirror/merge)
- [Replit: Betting on CodeMirror](https://replit.com/blog/codemirror)
- [Linear: keyboard-first](https://linear.app/features/level-up)
- [The Linear aesthetic, decoded](https://www.buildmvpfast.com/blog/linear-aesthetic-tokens-density-keyboard-first-ux-2026)

* [Telegram Bot API](https://core.telegram.org/bots/api)
* [Telegram Bot FAQ](https://core.telegram.org/bots/faq)
* [Telegram API: features and limits (SleekFlow)](https://sleekflow.io/blog/telegram-api)


## Phase 11 · Desktop-only, Rust core (added 2026-12-15)

Web support is dropped; the Hono/Node server is replaced by a Rust core inside Tauri. Full plan, tests and risks: `docs/PHASE11.md`. The sections above describe the app after Phase 11.
