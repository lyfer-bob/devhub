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
  - Example: an old task's idle Claude session logging a "background command stopped"
    notification must not give it points in the current sprint.
- Past sprints do not filter by status, because their tasks have usually moved on to deploy.

## 3. What a sprint is worth (capacity)

| Day | Points |
| --- | --- |
| Full working day (Mon–Fri) | **2** (`dayPoints`) |
| Half-day leave | 1 |
| Leave, company holiday, Break Down (BD) | 0 |
| Sat / Sun | 0 |
| Reported OT | hours ÷ 4, added on top |

- Without reported OT, **one day's tasks never add up to more than 2**.
- Normal sprint: 10 days × 2 = 20, minus 2 for the Break Down day = **18**.
- If BD falls on a leave day, the day is counted once (as leave).
  - Example: 3 days leave (BD was one of them) + 2 holidays → 5 days × 2 = **10**.

### Break Down days: free work

Work done on a Break Down day **never earns points**; that day is worth 0 and nothing from it
is split. The sprint points page and the copied summary still list **which tasks were
worked on each Break Down day**: tasks with a commit, a typed Claude prompt or a status change
that day. A BD that falls on a leave day is listed only if something was done anyway.

## 4. How the points are split between tasks

1. **Per day:** the counted tasks that have hours in the timesheet that day share that day's
   points by **hours × difficulty**.
2. **Leftover:** days with no hours on a counted task, and days still ahead, go into a pool.
   The pool is shared among the sprint's counted tasks by (hours in the sprint, at least 1) ×
   difficulty. So **the sprint always adds up to its capacity**.
3. Steps of **0.25**. Every task gets at least 0.25, and the parts always add up exactly.
4. Difficulty is 1–5, taken from a mapped Notion property. Otherwise it is estimated from
   commits and Claude sessions; with no data it defaults to 3.

Example day: A 5 h, B 3 h, both difficulty 3 → 15 : 9 → A 1.25 + B 0.75 = 2.

## 5. What counts as work time (timesheet activity)

- Commits on the task branch, status changes, and "in progress" status days.
- **Claude sessions: only days on which a person typed a prompt** (read from the transcript).
  These don't count:
  - tool results
  - task notifications such as "background command stopped"
  - slash-command echoes
  - meta entries
  - subagent (sidechain) turns
- The session file's "last modified" date alone does not count.

## 6. The copyable summary (Dashboard → Sprint points → Copy)

```
Sprint 12 (total 10 points)

DEV-101  3  points
DEV-102  2.75  points
DEV-103  2  points
DEV-104  1.75  points
DEV-105  0.5  points
```

- One line per task (`DEV-xxxx  N  points`), most points first. The total equals the capacity.
- After the tasks, one line per Break Down day with what was done on it (no points):

  ```
  Break Down days (no points):
  08/12: DEV-101, DEV-102
  ```

- The summary follows the UI language: with the Thai UI the same text is copied in Thai
  (`Sprint 12 (รวม 10 point)`, `วัน Break Down (ไม่นับ point):`).
- A split can be adjusted by hand, as long as the total stays the same: use the Timesheet
  manual override for that day.

## Settings (`/dashboard/config`)

| Key | Default | Meaning |
| --- | --- | --- |
| `dayPoints` | 2 | Points of a full working day |
| `pointStatuses` | `[]` (every task in the sprint) | Statuses counted in the current sprint (any case) |
| `defaultDifficulty` | 3 | Difficulty when nothing is known |
| `sprintAnchor` / `sprintAnchorNumber` / `sprintDays` | 2026-11-30 / 24 / 14 | Fallback only, when Notion has no dated sprints |
