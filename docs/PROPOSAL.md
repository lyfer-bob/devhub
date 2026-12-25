# DevHub — Proposal and Storyboard

4 Dec 2026 · Alex

> Note: this is the original proposal. Since Phase 11 DevHub is a desktop app (macOS/Windows) only; there is no web version any more. See `docs/PHASE11.md`.

## Summary

We propose building **DevHub**, one app for Mac and Windows that replaces Postman, SourceTree, Claude Code (the terminal window), Notion (the task part), Google Calendar, and the timesheet paperwork. It takes about **30 weeks** for one developer, with a usable web app from week 5 (the Git page).

**Today's problems**

- A working day means switching between 6–7 apps; every switch breaks focus and means looking things up again.
- The data is not connected: a Notion task does not know which branch it is on, which Claude session was used, or how long it took.
- At month end you have to reconstruct which task was worked on which day to fill in man-hours.
- Claude can only be given work while sitting at the computer.

**What DevHub gives**

1. Every tool in one window, everything searchable from Cmd/Ctrl+K.
2. Tasks, branches, Claude sessions and working hours linked automatically.
3. Timesheet and points computed for you, no reconstructing from memory.
4. Give Claude work and approve it from your phone via Telegram.
5. Data and tokens stay on your machine only.

## Version 1 scope

| Page | In v1 | Not in v1 |
| --- | --- | --- |
| Home / Today | Next meeting, tasks in progress, recent sessions, today's hours | Custom widgets |
| API Collection | Request/response, env, auth, Postman import/export, timing | Mock server, gRPC, team collaboration |
| Git Viewer | Graph, branches, compare, diff, blame | Commit, merge, rebase (left to Claude Code) |
| Claude Workspace | Project picker, chat, sessions, approval box | Complex multi-agent runs |
| Tasks (Notion) | Dashboard, board, table, calendar, property editing | Full Notion content editor |
| Calendar | Today, week, Join Meet button, notifications | Creating/editing events |
| Work dashboard | Sprint points, monthly timesheet, leave, export | Writing points back to Notion |
| Telegram Bot | task/hours commands, Claude runs + approval buttons | LINE, Slack (adapter prepared) |
| Connections | Sign in with Google/GitHub, local Claude Code or API key, Notion/Telegram tokens, setup wizard | Multi-user accounts |

The only user in v1 is you: no multi-user accounts and no cloud of our own.

## Success metrics

The project succeeds when DevHub is used for work every day for 2 weeks in a row without opening the old apps.

| Metric | Target |
| --- | --- |
| Apps open for daily work | From 6–7 down to 1 (+ the browser for meetings) |
| Time to fill in the timesheet at month end | At most 5 minutes (review, then export) |
| Time from "pick a task" to "Claude starts working" | At most 10 seconds (one button) |
| Page switch speed | Under 100 ms |
| Desktop app launch | Under 1 second |
| Tokens stored outside the OS keychain | 0 |
| Claude commands that edit files without approval (default) | 0 |

## Schedule, resources and costs

The schedule has 4 stages, each ending with something usable (phase details are in `PLAN.md`).

| Stage | Weeks | Delivers |
| --- | --- | --- |
| A · Foundations + dev tools | 1–12 | Designs for every page, Connections, Git Viewer, API Collection, Claude Workspace |
| B · Work | 13–18 | Tasks (Notion), Calendar + Home |
| C · Reports + mobile | 19–27 | Points/timesheet dashboard, Telegram Bot, polish |
| D · Desktop | 28–30 | Signed Mac + Windows apps with auto-update |

**Resources:** one developer using Claude Code as a coding assistant, one Mac and one Windows machine (or VM) for testing.

**Costs to plan for** (check current prices before approval):

- Claude usage (the current plan, or an API key billed by actual use)
- Apple Developer Program (yearly) to sign and notarize the Mac app
- A Windows code-signing certificate or a cloud signing service
- Everything else is free: Notion API, Google Calendar API, GitHub API, Telegram Bot API, all open-source libraries

For a single user, signing can be skipped (just allow the app on first launch), leaving only the Claude cost.

## Storyboard: a day with DevHub

The whole working day uses only DevHub and a phone; the only other app is Google Meet.

```text
┌────────────────────────┐ ┌────────────────────────┐ ┌────────────────────────┐
│ 1 · 08:50 · Home       │ │ 2 · 09:25 · Reminder   │ │ 3 · 09:45 · Tasks  ★   │
│ Start the day          │ │ Join the meeting       │ │ Start DEV-142          │
│ Meetings, tasks, hours │ │ Join → Google Meet     │ │ Branch + open Claude   │
└────────────────────────┘ └────────────────────────┘ └────────────────────────┘
┌────────────────────────┐ ┌────────────────────────┐ ┌────────────────────────┐
│ 4 · 10:00 · Claude     │ │ 5 · 11:30 · API        │ │ 6 · 14:00 · Git        │
│ Work with Claude       │ │ Test the API           │ │ Review code            │
│ Approve edits + diff   │ │ 200 OK · 182 ms        │ │ Compare with main      │
└────────────────────────┘ └────────────────────────┘ └────────────────────────┘
┌────────────────────────┐ ┌────────────────────────┐
│ 7 · 16:30 · Telegram ★ │ │ 8 · Month end · Dash ★ │
│ Work from the phone    │ │ Close the month        │
│ /claude, then Allow    │ │ Timesheet + export     │
└────────────────────────┘ └────────────────────────┘
★ = scenes where combining the apps helps most
```

## Storyboard scene by scene

The example is a made-up working day; all task names, repos and numbers are sample data.

| Scene | Time / page | User does | Screen shows |
| --- | --- | --- | --- |
| 1. Start the day | 08:50 · Home | Opens DevHub | Next meeting (Daily standup 09:30), open tasks, yesterday's 8 h, sprint points |
| 2. Join a meeting | 09:25 · Reminder | Clicks Join | "In 5 minutes" reminder → opens Google Meet in the browser |
| 3. Pick the work | 09:45 · Tasks | Drags DEV-142 to In progress and clicks "Start this task" | Creates branch `feature/DEV-142`, opens a Claude session with the task details, updates the status in Notion |
| 4. Work with Claude | 10:00 · Claude | Keeps prompting, clicks Allow | Answers stream in, approval cards with the diff of the files to be edited |
| 5. Test the API | 11:30 · API | Picks the Staging env and clicks Send | Status 200, 182 ms split into DNS/TLS/TTFB, pretty JSON with search |
| 6. Review code | 14:00 · Git | Compares `feature/DEV-142` with `main` | Graph coloured by branch, list of differing commits, side-by-side diff |
| 7. Out of the office | 16:30 · Telegram | Picks the session with a tap, types "add tests for login" | Bot reports progress, asks Claude's questions with buttons, summarises when done |
| 8. Close the month | Last day · Dashboard | Checks the timesheet, fixes 1–2 days, then exports | Man-hour calendar, leave, per-project summary, sprint points, Excel file |

These scenes can be seen in `docs/demo.html`.

## Risks and decisions

| Risk | Mitigation |
| --- | --- |
| Large scope (8 pages + bot) too much for one person | Ship one page at a time for own use; cut any page that is not really used |
| Automatic man-hour split does not match reality | Editable every day, with a review page before export |
| Notion / Agent SDK change their APIs | Separate adapter layer and pinned versions |
| The bot used by someone else | User ID allowlist + pairing code + bot off switch |

Decisions needed before starting:

- [ ] Approve the v1 scope in the table above
- [ ] Choose Tauri or Electron for desktop
- [ ] Confirm the Notion structure (Tasks, Projects, Leave, OT)
- [ ] Confirm the point formula
- [ ] Pick a design from demo.html and lock the design tokens
