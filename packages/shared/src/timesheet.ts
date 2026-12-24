import { z } from 'zod';

// Timesheet + points: what the core sends (it does the sums, `dashboard/rules.rs`) and the UI shows.

export const TsRecord = z.object({
  date: z.string(),
  /** Notion page id (null for leave rows / unknown). */
  pageId: z.string().nullable(),
  taskId: z.string(),
  title: z.string().default(''),
  projectName: z.string(),
  projectCode: z.string(),
  manHour: z.number(),
});
export type TsRecord = z.infer<typeof TsRecord>;

export const TsDay = z.object({
  date: z.string(),
  /** 0 = Sunday … 6 = Saturday. */
  dow: z.number().int(),
  kind: z.enum(['work', 'leave', 'half', 'holiday', 'bd', 'off', 'ot', 'empty', 'future']),
  /** Leave type / holiday name / "OT". */
  label: z.string(),
  records: z.array(TsRecord),
  total: z.number(),
  otHours: z.number(),
  overridden: z.boolean(),
  /** A Break Down meeting was set on a day that is leave instead (shown as a small badge). */
  bd: z.boolean().optional(),
});
export type TsDay = z.infer<typeof TsDay>;

/** Matches the half-day suffix in either language (labels may come from the core). */
export const HALF_DAY_SUFFIX = / \((?:ครึ่งวัน|half[- ]day)\)$/i;

export const TsSummary = z.object({
  totalHours: z.number(),
  workDays: z.number(),
  weekdays: z.number(),
  leaveDays: z.number(),
  leaveByType: z.record(z.string(), z.number()),
  holidays: z.number(),
  /** BD (break down) office days. */
  bdDays: z.number().default(0),
  otHours: z.number(),
  emptyDays: z.number(),
  byProject: z.array(z.object({ name: z.string(), code: z.string(), hours: z.number() })),
});
export type TsSummary = z.infer<typeof TsSummary>;

// --- Points -----------------------------------------------------------------------------

export const PointsConfig = z.object({
  defaultDifficulty: z.number().int().min(1).max(5).default(3),
  sprintDays: z.number().int().min(1).max(60).default(14),
  /** First day of some sprint (local YYYY-MM-DD); others follow every `sprintDays`. */
  sprintAnchor: z
    .string()
    .regex(/^\d{4}-\d{2}-\d{2}$/)
    .default('2026-11-30'),
  /** Number shown for the anchor sprint. */
  sprintAnchorNumber: z.number().int().default(24),
  /** Points for one full working day (8 h); half-day leave half, OT hours at the same rate. */
  dayPoints: z.number().min(0.25).max(20).default(2),
  /** Task statuses (Notion names, any case) counted in the current sprint. */
  pointStatuses: z.array(z.string().max(100)).max(50).default([]),
});
export type PointsConfig = z.infer<typeof PointsConfig>;
export const DEFAULT_POINTS: PointsConfig = PointsConfig.parse({});

/** Sprint containing `date` (local YYYY-MM-DD) from the anchor and length. */
export function sprintOf(date: string, cfg: PointsConfig = DEFAULT_POINTS) {
  const day = (s: string) => {
    const [y, m, d] = s.split('-').map(Number) as [number, number, number];
    return Date.UTC(y, m - 1, d) / 86_400_000;
  };
  const idx = Math.floor((day(date) - day(cfg.sprintAnchor)) / cfg.sprintDays);
  const startDay = day(cfg.sprintAnchor) + idx * cfg.sprintDays;
  const iso = (n: number) => new Date(n * 86_400_000).toISOString().slice(0, 10);
  return {
    number: cfg.sprintAnchorNumber + idx,
    start: iso(startDay),
    /** Inclusive. */
    end: iso(startDay + cfg.sprintDays - 1),
  };
}

// --- API responses (/api/dashboard) -----------------------------------------------------

export const TimesheetResponse = z.object({
  month: z.string(),
  days: z.array(TsDay),
  summary: TsSummary,
  /** Which Notion properties were used for leave / OT (null = not mapped). */
  sources: z.object({ leave: z.string().nullable(), ot: z.string().nullable() }),
  /** Names that mark the user's own leave in calendar event titles. */
  leaveNames: z.array(z.string()).default([]),
});
export type TimesheetResponse = z.infer<typeof TimesheetResponse>;

/** A task that can be picked for a manual edit of a day. */
export interface TimesheetTask {
  pageId: string;
  taskId: string;
  title: string;
  projectName: string;
  projectCode: string;
}

const Sprint = z.object({ number: z.number(), start: z.string(), end: z.string() });

/** `GET /dashboard/people`: everyone with a task assigned to them, the user first. */
export const PeopleResponse = z.object({
  /** Name of the Notion property the names come from (null: none is mapped). */
  property: z.string().nullable(),
  people: z.array(z.object({ id: z.string(), name: z.string(), me: z.boolean() })),
  /** People the saved Tasks filter already narrows to. */
  filtered: z.array(z.string()),
});
export type PeopleResponse = z.infer<typeof PeopleResponse>;

/** Who a dashboard answer is about. */
const Whose = {
  /** The picked person (null: nobody was picked). */
  person: z.object({ id: z.string(), name: z.string() }).nullable(),
  /** False for someone else: commits, sessions and hours on this computer are not theirs. */
  own: z.boolean(),
};

export const PointsResponse = z.object({
  ...Whose,
  /** Everyone's tasks are counted, on the user's own days. */
  wholeTeam: z.boolean(),
  sprint: Sprint,
  isCurrent: z.boolean(),
  /** The last day of the sprint this person works; null when they work on none. */
  lastWorkDay: z.string().nullable(),
  /** Plain text to pass on to the lead: total, one line per task, Break Down days. */
  summary: z.string(),
  tasks: z.array(
    z.object({
      pageId: z.string(),
      taskId: z.string(),
      title: z.string(),
      sprint: z.number(),
      /** Hours and days worked on it inside this sprint. */
      hours: z.number(),
      days: z.number(),
      difficulty: z.object({
        value: z.number(),
        source: z.enum(['notion', 'estimated', 'default']),
        why: z.string(),
      }),
      points: z.number(),
      /** One line per day: its share of that day's points. */
      why: z.array(z.string()),
    }),
  ),
  total: z.number(),
  /** Points the whole sprint can hold: full days × dayPoints, half days half, plus reported OT. */
  capacity: z.object({
    points: z.number(),
    normal: z.number(),
    ot: z.number(),
    /** Points no counted task could take (no task in the chosen statuses). */
    unassigned: z.number().default(0),
    /** Points of the days up to today (the whole sprint once it is over). */
    soFar: z.number(),
    daysSoFar: z.number(),
    halfDaysSoFar: z.number(),
    fullDays: z.number(),
    halfDays: z.number(),
    leaveDays: z.number(),
    holidays: z.number(),
    bdDays: z.number(),
  }),
  /** Break Down days: no points ("free" work), but what was worked on that day. */
  breakdown: z
    .array(
      z.object({
        date: z.string(),
        label: z.string(),
        tasks: z.array(z.object({ pageId: z.string(), taskId: z.string(), title: z.string() })),
      }),
    )
    .default([]),
  totalTasks: z.number(),
  history: z.array(Sprint.extend({ points: z.number(), capacity: z.number() })),
  config: PointsConfig,
  difficultyProperty: z.string().nullable(),
});
export type PointsResponse = z.infer<typeof PointsResponse>;

// --- Dashboard overview (/api/dashboard/overview) ----------------------------------------

export const OverviewTask = z.object({
  pageId: z.string(),
  url: z.string(),
  taskId: z.string(),
  title: z.string(),
  status: z.string(),
  /** To-do / In progress / Complete (Notion status group), lower-cased: todo | doing | done. */
  group: z.enum(['todo', 'doing', 'done']),
  due: z.string().nullable(),
});
export type OverviewTask = z.infer<typeof OverviewTask>;

export const UpcomingDay = z.object({
  date: z.string(),
  kind: z.enum(['holiday', 'leave', 'half', 'bd']),
  label: z.string(),
});
export type UpcomingDay = z.infer<typeof UpcomingDay>;

export const OverviewResponse = z.object({
  ...Whose,
  today: z.string(),
  sprint: z.object({
    number: z.number(),
    start: z.string(),
    end: z.string(),
    /** Weekdays left including today (holidays / leave not subtracted). */
    daysLeft: z.number(),
    tasks: z.array(OverviewTask),
  }),
  /** Not-done sprint tasks due within 3 days, or overdue. */
  due: z.array(OverviewTask.extend({ overdue: z.boolean() })),
  month: z.object({
    month: z.string(),
    hours: z.number(),
    /** Expected hours up to today (8 h per working day, 4 h on half-day leave). */
    target: z.number(),
    /** Past weekdays with no data (need a manual entry). */
    emptyDays: z.array(z.string()),
    bdDays: z.number(),
    leaveDays: z.number(),
  }),
  /** Leave in the current year by type: taken (up to today) and planned (after today). */
  leaveYear: z.array(z.object({ type: z.string(), taken: z.number(), planned: z.number() })),
  /** Holidays, leave and BD days in the next 30 days. */
  upcoming: z.array(UpcomingDay),
  /** Commits per day for the last 14 days (oldest first). */
  commits: z.array(z.object({ date: z.string(), count: z.number() })),
});
export type OverviewResponse = z.infer<typeof OverviewResponse>;
