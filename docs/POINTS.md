# Sprint points: the rules

These are the rules DevHub uses today. Change them only on purpose, with tests.
`CLAUDE.md` (Business rules → Points) is the short form; this file is the full one.

Points are **display only**. They are never written back to Notion. The sprint page has a
plain-text summary you can copy.

## 1. Which sprint

- Sprint number and dates come from **Notion's Sprint database**. The Tasks filter follows its
  relation, e.g. `Sprint 12` = 7–18 Dec, status Current. DevHub's own anchor
  (`sprintAnchor`) is only a fallback when Notion has no dated sprint pages.
- A sprint is 2 weeks (10 working days, Mon–Fri). In DevHub the weekend after it belongs to it
  too, so weekend OT is counted.

## 2. Which tasks count

- Only tasks that Notion puts **in that sprint** (the task's `Sprint` relation).
- **Current sprint: only the statuses in `pointStatuses`** (e.g. `In progress`, `In review`;
  empty = every task in the sprint). Other statuses (backlog, cancelled, ready to deploy, …) get
  no points.
- A task from another sprint **never** gets points, even if it shows activity that day.
  - Example: a late fix committed for a task of the last sprint gives it no points in this one.
- **Only the tasks of one person** (their name in the mapped Assignee property), see section 7.
- Past sprints do not filter by status, because their tasks have usually moved on to deploy.

## 3. What a sprint is worth

**Points are for man-days that have been worked: 1 man-day = 2 points.** The current sprint shows the
points of its days **up to and including today**; it grows by 2 with each working day and reaches its
full worth on the last one. Days still ahead give nothing yet. A past sprint shows all its days.

- Example: Monday is the Break Down day, today is Thursday, no holiday and no leave → Tuesday,
  Wednesday, Thursday = 3 man-days × 2 = **6 points**.
- The page shows both numbers: `6 / 16 pt` = points so far / what the whole sprint can give
  (**capacity**, the same table over all its days).

| Day | Points |
| --- | --- |
| Full working day (Mon–Fri) | **2** (`dayPoints`) |
| Half-day leave | 1 |
| Leave, company holiday (from Notion, or `DEVHUB_HOLIDAYS` in the settings file), Break Down (BD) | 0 |
| Sat / Sun | 0 |
| Reported OT | hours ÷ 4, added on top |

- Without reported OT, **one day's tasks never add up to more than 2**.
- Normal sprint: 10 days × 2 = 20, minus 2 for the Break Down day = **18**, the most a sprint can
  give without OT. Holidays and leave lower it.
- If BD falls on a leave day, the day is counted once (as leave).
  - Example: 3 days leave (BD was one of them) + 2 holidays → 5 days × 2 = **10**.

### Break Down days: free work

The **first day of a sprint is its Break Down day**. DevHub reads it from the calendar (`BD …` /
`Break Down …`); a sprint with none there has it on its first weekday. If that day is a holiday or a
leave day, it stays one and nothing more is taken off. (The Timesheet page shows only Break Down days
that are in the calendar.)

Work done on a Break Down day **never earns points**; that day is worth 0 and nothing from it
is split. The sprint points page and the copied summary still list **which tasks were
worked on each Break Down day**: tasks with a commit (documents too) or a changed
task text that day. A BD that falls on a leave day is listed only if something was done anyway.

## 4. How the points are split between tasks

1. **Per day:** the counted tasks worked on that day (section 5) share that day's points by
   **hours × difficulty**. The hours are the day's 8 h split by the number of commits (and 1 for a
   changed task text), or the hours typed by hand for that day.
2. **A working day without any work on a counted task** goes with the tasks of the **next day** that
   has some in the sprint (work is often committed a day later), else with those of the last one
   before it. So **the tasks always add up to the points of the days so far**, and a task without
   work gets none. **Why this many?** names the day it went with.
3. Steps of **0.25**. Every task gets at least 0.25, and the parts always add up exactly.
4. Difficulty is 1–5, taken from a mapped Notion property. Otherwise it is estimated from
   the number of commits; with no data it defaults to 3.

Example day: A 5 h, B 3 h, both difficulty 3 → 15 : 9 → A 1.25 + B 0.75 = 2.

## 5. What counts as work

A task was worked on that day (user rules 2026-12-30) when one of these happened:

- **Code was committed for it**, on its branch. A commit that only changes documents (`.md`, `docs/`)
  does not count by itself.
  - **A commit counts for one task only**, also when later branches were cut from the task's branch and
    hold it too: the task its subject names first, else the task of the smallest branch that holds it.
- **The text of its Notion page changed**: test results, a new scope, more detail. DevHub reads the
  edit time of each block.
  - Edits by the user count, and edits through the Notion integration DevHub is connected with (Claude
    writes through it). Edits by other people don't.
  - The text a task is made with (the first hour after the page was made) does not count.
  - Only the user's own tasks that changed in the last 45 days are read, a few at each scan.
  - Notion keeps only the first and the last edit of a block. A day in between is known only when DevHub
    scanned it then.

These **don't count**:

- a changed status or any other property, and comments
- being in progress
- Claude sessions, however long. (The daily report still uses them.)

For someone else in the person filter only Notion is known, see section 7.

## 6. The copyable summary (Dashboard → Sprint points → Copy)

```
Sprint 12 (total 10 points)

DEV-101  3  points
DEV-102  2.75  points
DEV-103  2  points
DEV-104  1.75  points
DEV-105  0.5  points
```

- One line per task (`DEV-xxxx  N  points`), most points first. The total is the points so far
  (section 3).
- After the tasks, one line per Break Down day with what was done on it (no points):

  ```
  Break Down days (no points):
  08/12: DEV-101, DEV-102
  ```

- The summary follows the UI language: with the Thai UI the same text is copied in Thai
  (`Sprint 12 (รวม 10 point)`, `วัน Break Down (ไม่นับ point):`).
- A split can be adjusted by hand, as long as the total stays the same: use the Timesheet
  manual override for that day.
- For someone other than the user, the first line has their name: `Sprint 12 · Sam (total 16 points)`.

## 7. Whose points (the person filter)

The top bar of Home, Tasks and Dashboard has a person filter. Its names come from the mapped
Assignee property. A pick is for **all pages**, or for **only this one** (Home, Tasks, Overview and
Sprint points can each show another person). It is saved in the app (`personFilter` in
`/settings`) and stays until it is changed.

| Picked | Tasks that count | Days (leave, OT, holidays) |
| --- | --- | --- |
| Nobody yet (first start) | Everyone's, or the people named by an Assignee condition in the Tasks filter | The user's |
| The user | The user's tasks | The user's |
| Someone else | That person's tasks | Theirs: leave rows with their name, calendar events with their name in the title, OT rows with their name or on their tasks |
| Everyone | Everyone's | The user's: the page says that all tasks share one person's points |

- The tasks still add up to that person's points so far. A task with two assignees counts for both.
- **Commits, changed task texts and manual hours are the user's own**, so they never count for someone
  else. For them a day is split by the status changes and in-progress days that DevHub saw in Notion.
  Days without any go into a pool, shared among the sprint's counted tasks by (hours in the sprint, at
  least 1) × difficulty.
- DevHub knows which person is the user from **This is me** (Overview), else from the leave names
  on the Timesheet page, else from the people in the Tasks filter. Until then it shows commits and
  hours for nobody.
- The Timesheet page, its export and the Telegram bot (`/hours`, the summary it sends on the last
  working day of a sprint) are always the user's own.

## 8. From points to the timesheet

The timesheet **follows the points** (user decision 2026-12-26), so both always name the same tasks:
**2 points = 1 man-day = 8 h**, 1 point = 4 h, 0.25 point = 1 h (`dayPoints` changes the rate).

1. The points of a sprint are worked out first (sections 1 to 5). **A day shows exactly the tasks that
   have points on that day** (user rule 2026-12-30); a task that only changed its status, or whose
   status does not count, is not there.
2. A task's hours on a day = its points of that day × 4, in steps of 0.5 h. Example: DEV-101 is the only
   task with work on Tuesday → 2 points, 8 h.
3. Every full day is exactly 8 h, half-day leave 4 h. The points page shows the same hours.

What stays as it is:

- **Hours typed by hand.** That day keeps them, and its points are split by them. Other days don't
  change.
- **Overtime reported on a task** stays on that task and day.
- Leave, holidays, days ahead, and Break Down days. A sprint's first day that is a Break Down day only
  by the rule in section 3 (not in the calendar) shows its work.
- A sprint without any counted task, and everything while DevHub does not know which person is the
  user: those days are split by the work of section 5 alone, and a day
  without any stays empty.

Points of the current sprint change as it goes on, so its earlier days can still change until the sprint
is over. A past sprint counts its tasks whatever their status (section 2).

## Settings (`/dashboard/config`)

| Key | Default | Meaning |
| --- | --- | --- |
| `dayPoints` | 2 | Points of a full working day |
| `pointStatuses` | `[]` (every task in the sprint) | Statuses counted in the current sprint (any case) |
| `defaultDifficulty` | 3 | Difficulty when nothing is known |
| `sprintAnchor` / `sprintAnchorNumber` / `sprintDays` | 2026-11-30 / 24 / 14 | Fallback only, when Notion has no dated sprints |
