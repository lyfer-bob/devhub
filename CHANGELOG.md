# Changelog

## 1.2.0 — 2026-12-24

- **Sprint points on your phone**: turn it on on the Telegram page and the bot sends you your own
  points at 17:00 (or a time you pick) on your last working day of each sprint, ready to forward to
  your lead. Holidays and leave are skipped; if the computer was off, it is sent when DevHub runs
  again. **Send now** sends the points so far.
- **Daily report on your phone**: turn it on on the Telegram page and the bot sends what you did at
  17:00 (or a time you pick) on every working day: each task's ID and title, what was done, the
  problem and how it was solved, in plain Thai or English. Claude writes it from the task's Notion
  page and your commits, with your own Claude login; a problem nobody noted is not made up.
  Only tasks you wrote code for in your **work hours** are in it (08:30–17:00, or the hours you set
  there), plus overtime that names a task. New statuses, documents and evening work stay out.
  Each task has headings with short points: done, problem, solution. No test counts or side work.
- **Claude: a tidier chat.** Tool calls in a row are one line, "Edited 7 files, ran 4 commands
  +376 −34". Click it to see them, click one to see its details. Find still looks inside.
- **Tasks only your lead may change**: name the statuses in `DEVHUB_LOCKED_STATUSES` in the settings
  file (e.g. Ready to Deploy). DevHub, and Claude in DevHub, change nothing on those tasks, move no
  task there, and leave them out of the daily report.
- **Company holidays of your own**: `DEVHUB_HOLIDAYS` in the settings file holds the holidays your
  Notion database does not have yet, so points, timesheet and Telegram skip them already.
- **Telegram, safer**: `/claude`, `/resume`, `/task` and replies to Claude that were sent while
  DevHub was off are no longer carried out when it starts later. The bot tells you to send them again.
- **Fixed**: the Tasks page kept showing "Could not reach Notion" from an earlier sync while a new
  one was already running.
- **Copy a task ID**: a button on the Task ID row of an open task copies it, like in Notion.
- **Fixed**: the message box on the Claude page is white in the light theme and its hint is darker.
- **Fixed**: the cost of a Claude session grew far too high, because each time you continued the
  session its earlier cost was added again. A session that shows a wrong cost corrects itself at its
  next reply.
- **Fixed**: an approval request was lost when Telegram was busy, and `/hours` could count
  colleagues' tasks in your points.

## 1.1.0 — 2026-12-24

- **See one person's work**: pick a person in the top bar and Home, Tasks, the dashboard overview and
  the sprint points show only theirs, with the points and the summary for the lead worked out again.
  Pick for all pages, or only for the page you are on. DevHub remembers it.
- **Sprint points follow the days you have worked**: the current sprint counts 2 points for each
  man-day up to today (after its Break Down day, without holidays and leave) and shows what the whole
  sprint can give next to it. Days still ahead no longer count.
- **Fixed**: with an Assignee in the Tasks filter, sprint points were still shared with the whole
  team's tasks. They now go only to the tasks of the people in the filter.
- **The version of the app** shows under its name in the sidebar.
- **Fixed**: a cookie with an absurdly long `Max-Age` made the API client's request fail.
- **Dates** now use the maintained `jiff` library instead of `chrono`, which its authors no longer
  maintain. Days, hours and points are the same as before.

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
