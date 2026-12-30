# Changelog

## 1.5.0 — 2026-12-30

- **Start this task works like asking for it yourself**: a short message instead of the whole Notion page, which
  is attached as a file. A project with a `CLAUDE.md` keeps its own steps, and DevHub no longer makes a branch
  there: its name and base follow the rules of the project. Other git folders still get `feature/<ID>-…`.
- **One session per task**: a task that was started shows **Continue this task**. A new session is one more click.
- **A shorter session list**: sessions of finished tasks and all but the 8 newest others fold away. Nothing is
  deleted, and what is open or running stays in sight. A task's session has the task's ID and title.
- **Claude asks with buttons** in every DevHub chat, the recommended answer first, not with a numbered list.
- **Timesheet and sprint points count real work only**: a task counts on a day when you committed code for it, or
  when the text of its Notion page changed (test results, a new scope; by you or by Claude through the Notion
  connection). A changed status alone and Claude sessions no longer count. Each day lists exactly the tasks that
  have points on that day; a working day without any goes with the next one. **Days already past can change** the
  next time DevHub scans; hours typed by hand stay.
- **Fixed**: the timesheet, sprint points and daily report could give a day to the wrong task. A commit counted
  for every task branch cut after it, and a long Claude session counted whole for the task of its last branch in
  the daily report. Now a commit counts for one task, and a session for the tasks worked on in it that day.
- **Fixed**: DevHub's undo points stood in the Git graph and in its search as "devhub undo point". They are hidden
  there now; **Undo** in the chat works as before.
- **Fixed**: a new session was missing from the list until Claude's first turn ended.
- **Fixed**: the **Linked task** box beside a chat always said that no task was linked.
- **Start this task asks Claude for proof**: before Claude calls the work done, it makes a bug happen first and
  shows that it is gone, runs every check of the project, captures what can be seen on a screen, and says
  what is not tested yet.

## 1.4.1 — 2026-12-28

- **Fixed**: a large picture in a task (or one attached to a Claude message) opened with its lower part
  out of reach and an empty space on top. It now opens whole, whatever its shape. Click it, or use **+**
  and **−**, to enlarge; then scroll or drag to look around. **Esc**, **✕** or a click beside it closes.
- **Fixed**: opening a long Claude session with many pictures left up to 2 GB of memory in use. It now
  opens faster and gives the memory back at once.
- **Fixed**: when background work of Claude ended, its raw `<task-notification>` text stood in the chat as
  if you had typed it. It is one short line now; so is the summary Claude writes when a chat gets long.
- **Fixed**: a message with a Unicode line separator (U+2028, sometimes in copied text) never reached
  Claude.
- **Fixed**: the daily report could arrive with only the commit messages when the computer slept while Claude
  was writing it. DevHub now waits until the computer stays awake, and asks Claude up to three times before
  it sends the commits instead.

## 1.4.0 — 2026-12-26

- **The timesheet follows the sprint points**: 2 points = 8 h. It lists only the tasks that have points,
  a task with 2 points gets a whole day of its own, and a task's hours over the sprint are its points × 4.
  Hours you typed yourself stay. This also changes the days of past months.
- **Telegram: leave a session.** `/leave` (or **Leave session** under the session message) stops sending your
  messages to it, and **Cancel** closes the session menu without choosing.
- **Telegram: change a task's status by tapping.** `/tasks` lists your tasks as buttons: tap one, then its
  new status; **All tasks** shows the ones not in progress. `/task 142 done` still works, now with the number alone too.
- **Telegram: less to type.** `/git` shows your repos as buttons, small typing mistakes are understood or get a
  hint, and a message that waits for a session is shown above the choices.
- **Fixed**: `/claude acme web …` started in another project whose name also has the word "acme". Names with
  spaces work now, and when the project is not clear you are asked.
- **Fixed**: `/tasks` and `/today` on Telegram listed everybody's tasks; the filter of the Tasks page counts now.
- **Fixed**: half-day leave without any work that day was worth 2 points instead of 1.
- **Fixed**: Home no longer scrolls sideways when a recent Claude session has a very long title.

## 1.3.0 — 2026-12-25

- **Telegram: talk to Claude without commands.** Tap a session once (`/sessions`, or type first and
  tap where it goes), then just type. No more session ids; `/resume` is gone, `/new`
  starts a new session, and the chat's menu button lists the commands.
- **Telegram: no more Allow for every command.** Claude works from the phone in Auto mode, as in the
  app. If it is unsure about one, the message now also has **Allow all in this session**. Dangerous
  commands (push, delete, …) and ones DevHub cannot read are still confirmed one by one. `/mode` changes the mode with a tap,
  `/mode auto` at once.
- **Telegram: answer Claude's questions by tapping**, also several at once: options with their
  explanation, several picks, your own words, then **Send answer** or **Change an answer**.
- **Telegram**: a **Stop** button while Claude works, a short progress message, the answer as a
  message of its own (so the phone rings), and a session at work in the app can be picked up on the
  phone.
- **Telegram: Claude's answers are formatted**: bold, code, links and lists instead of `**` and
  backticks. Tables become lists, which fit a phone.
- **Git: clone from a URL.** Add repo → **Clone from URL**: paste an https or SSH address (or a GitHub
  page), pick the folder to put it in, and follow the progress or stop it. Private repos use the
  sign-in your git or GitHub CLI already has. Submodules are not fetched.
- A build made on your own machine now says **(pre-release)** after its version, so it is not mistaken
  for the published release.
- **Fixed**: the Telegram bot stayed off when DevHub opened while macOS was still asking for your
  Keychain password, as it does after an update. The Telegram page now says why, and the bot starts
  by itself once the password is entered.
- **Fixed**: an approval that did not reach the phone (no network for a moment) is sent again.
- **Fixed**: after **Unpair**, a Claude run still open kept writing to the old phone.
- **Security**: passwords written in bold, as code or in JSON are now hidden in Telegram messages and
  files too. A picture's caption is no longer sent to Claude as if it were the whole message.
- **Fixed**: a faint delete button lay over the name of a session while Claude was working in it.
- **Fixed**: the bot also stayed off when there was no network yet as DevHub opened. It now keeps
  trying.
- **Claude: a brake on MCP servers.** If Claude calls tools of your MCP servers more than 40 times
  within a minute, for example because a text it read told it to, DevHub asks you before it goes on,
  in Auto mode too. Normal use is not asked about. Approval messages in Telegram now also show what
  an MCP tool is about to do.
- **Security: "Do you trust this folder?"** A project folder can bring its own Claude Code settings,
  MCP servers or git hooks that run programs on your computer. DevHub now asks once before Claude
  starts in such a folder. Projects you already have, and folders you trusted in Claude Code, are
  not asked about.
- **Security**: looking at a repo on the Git page no longer runs programs named in that repo's own
  git settings (a zip or a shared folder can bring those, a clone does not).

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
