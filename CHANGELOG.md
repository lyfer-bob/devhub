# Changelog

## 1.0.0 — 2026-12-23

The first public release. DevHub is a local-first desktop app (macOS and Windows; Tauri 2 with a
Rust core) that puts one developer's daily tools in one window.

### API client

- **Import** Postman v2.1 collections and OpenAPI 3 documents (URL or file).
- **Environments** with secrets in the OS keychain, search across collections, pre-request and test
  scripts in a sandbox, HTML responses in a sandboxed frame.

### Git viewer

- **Commit graph** that stays smooth on 50,000 commits, with side-by-side diffs, blame, file history
  and branch compare. The commit message always shows, also with many parallel branches.
- **Faster on big repos**: DevHub writes git's commit-graph cache once for repos that have none.
  `core.commitGraph=false` is honoured.

### Claude Code

- **Sessions per project**: start, resume and fork, with a model and effort picker.
- **Auto mode** that does not stop for routine commands. `rm -rf`, `git push --force` and reading
  `.env` are blocked in every mode, and git commands that change the repo get an undo point first.
- **Running bar**: commands and background tasks with their elapsed time and a Stop button.
- **Attach files**: paste a picture, drop files or pick them (10 files of 20 MB each; `.env` files are
  refused).
- **Suggested next prompt** in grey; Tab fills it in. Unsent text is kept per session.
- **Links in answers open**: websites in the browser, project files in a viewer at the right line,
  Notion tasks inside DevHub.
- **Find in a session**: Cmd/Ctrl+F searches the whole conversation, older messages and tool output
  included, and stays fast in very long sessions.
- **Stays up to date**: DevHub runs `claude update` in the background after it starts and once a day,
  never while Claude is working. The version, **Update now** and an off switch are on the Claude card
  of the Connections page.

### Tasks, calendar and time

- **Tasks**: your Notion database as board, table or calendar, quick with ten thousand tasks too;
  start a Claude session on a task's branch in one click.
- **Calendar**: Google Calendar (read-only) with Meet links, the next meeting in the top bar and a
  reminder 5 minutes before.
- **Timesheet**: 8 h a day split by activity, leave and holidays; edit a day by typing part of a
  task's name; Excel and CSV export.
- **Sprint points** from hours × difficulty (rules in `docs/POINTS.md`).

### Everywhere

- **Telegram bot**: pairing code, allowlist, approvals from the phone, kill switch.
- **Connections page** for all five services, each one optional, with a **Test** button that really
  calls the service. The setup wizard opens only when you ask for it.
- **Easy to start**: pick a folder in the system's window instead of typing its path, and every page
  whose service is not connected has a button to the next step.
- **English and Thai**, dark and light themes, Cmd/Ctrl+K command palette.
- **Settings file**: an optional `.env` for plain settings (`.env.example`); secrets are refused.
- **Security**: secrets only in the OS keychain, no listening port, strict CSP, least-privilege Tauri
  capabilities. See `docs/SECURITY.md`.
