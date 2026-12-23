import { z } from 'zod';
import { t } from './i18n.ts';

// Google Calendar. Read-only: scope calendar.readonly.

export const Attendee = z.object({
  name: z.string(),
  email: z.string().optional(),
  /** needsAction | declined | tentative | accepted */
  status: z.string(),
  self: z.boolean().optional(),
  organizer: z.boolean().optional(),
});
export type Attendee = z.infer<typeof Attendee>;

export const CalEvent = z.object({
  id: z.string(),
  title: z.string(),
  /** ISO date-time, or YYYY-MM-DD for all-day events. */
  start: z.string(),
  end: z.string(),
  allDay: z.boolean(),
  location: z.string().nullable(),
  /** Plain text (HTML from Google is stripped in the core). */
  description: z.string(),
  meetUrl: z.string().nullable(),
  htmlLink: z.string().nullable(),
  attendees: z.array(Attendee),
  /** The signed-in user's own response, if invited. */
  myStatus: z.string().nullable(),
  attachments: z.array(z.object({ title: z.string(), url: z.string() })),
});
export type CalEvent = z.infer<typeof CalEvent>;

export const CalendarState = z.object({
  /** OAuth client configured (Desktop app client ID). */
  hasClient: z.boolean(),
  connected: z.boolean(),
  account: z.string().nullable(),
  events: z.array(CalEvent),
  syncedAt: z.string().nullable(),
  error: z.string().nullable(),
  /** Sign-in waiting for the browser callback. */
  signingIn: z.boolean(),
});
export type CalendarState = z.infer<typeof CalendarState>;

export const GoogleClientBody = z.object({
  clientId: z
    .string()
    .trim()
    .regex(/^[\w.-]+\.apps\.googleusercontent\.com$/, {
      error: () =>
        t(
          'Client ID must end with .apps.googleusercontent.com',
          'Client ID ต้องลงท้ายด้วย .apps.googleusercontent.com',
        ),
    }),
  clientSecret: z.string().trim().max(200).default(''),
});
export type GoogleClientBody = z.infer<typeof GoogleClientBody>;

/** Events from now on that have not ended, soonest first (all-day events excluded). */
export function upcoming(events: CalEvent[], now = Date.now()): CalEvent[] {
  return events
    .filter((e) => !e.allDay && Date.parse(e.end) > now && e.myStatus !== 'declined')
    .sort((a, b) => Date.parse(a.start) - Date.parse(b.start));
}

/** "in 12 min" / "in 3 h 18 min" / "In a meeting" (Thai: "อีก 12 นาที" / "กำลังประชุม"). */
export function until(startIso: string, now = Date.now()): string {
  const mins = Math.round((Date.parse(startIso) - now) / 60_000);
  if (mins <= 0) return t('In a meeting', 'กำลังประชุม');
  if (mins < 60) return t(`in ${mins} min`, `อีก ${mins} นาที`);
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  if (h >= 24) {
    const d = Math.floor(h / 24);
    return t(d === 1 ? 'in 1 day' : `in ${d} days`, `อีก ${d} วัน`);
  }
  return m ? t(`in ${h} h ${m} min`, `อีก ${h} ชม. ${m} นาที`) : t(`in ${h} h`, `อีก ${h} ชม.`);
}

/** Events the reminder should fire for now (start within `leadMs`, not started yet). */
export function dueForReminder(
  events: CalEvent[],
  now: number,
  fired: Set<string>,
  leadMs = 5 * 60_000,
): CalEvent[] {
  return events.filter((e) => {
    if (e.allDay || e.myStatus === 'declined' || fired.has(e.id)) return false;
    const t = Date.parse(e.start) - now;
    return t > 0 && t <= leadMs;
  });
}
