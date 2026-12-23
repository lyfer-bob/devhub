import { dateFormat, getLang, t, type CalEvent } from '@devhub/shared';

// Pure helpers for the Calendar page, Home and the top-bar pill (unit-tested).

// Thai names as the app always showed them (Intl's Thai weekdays read "วันศุกร์" / "ศุกร์").
const TH_DAYS = ['อาทิตย์', 'จันทร์', 'อังคาร', 'พุธ', 'พฤหัสบดี', 'ศุกร์', 'เสาร์'];
const TH_DAYS_SHORT = ['อา.', 'จ.', 'อ.', 'พ.', 'พฤ.', 'ศ.', 'ส.'];

/** "Friday" / "ศุกร์". */
export const weekdayLong = (d: Date): string =>
  getLang() === 'th' ? TH_DAYS[d.getDay()]! : dateFormat({ weekday: 'long' }).format(d);

/** "Fri" / "ศ.". */
export const weekdayShort = (d: Date): string =>
  getLang() === 'th' ? TH_DAYS_SHORT[d.getDay()]! : dateFormat({ weekday: 'short' }).format(d);

/** "December" / "ธันวาคม". */
const monthLong = (d: Date): string => dateFormat({ month: 'long' }).format(d);

/** Local YYYY-MM-DD. */
export function dayKey(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

export function addDays(d: Date, n: number): Date {
  const x = new Date(d);
  x.setDate(x.getDate() + n);
  return x;
}

export function startOfDay(d: Date): Date {
  const x = new Date(d);
  x.setHours(0, 0, 0, 0);
  return x;
}

/** Monday of d's week. */
export function startOfWeek(d: Date): Date {
  const x = startOfDay(d);
  x.setDate(x.getDate() - ((x.getDay() + 6) % 7));
  return x;
}

/** First day of d's month, `n` months later. */
export function addMonths(d: Date, n: number): Date {
  return new Date(d.getFullYear(), d.getMonth() + n, 1);
}

/** "December 2026" / "ธันวาคม 2026". */
export function monthTitle(d: Date): string {
  return `${monthLong(d)} ${d.getFullYear()}`;
}

/** Whole Monday-first weeks covering d's month (4–6 rows of 7 days). */
export function monthGrid(d: Date): Date[] {
  const first = new Date(d.getFullYear(), d.getMonth(), 1);
  const last = new Date(d.getFullYear(), d.getMonth() + 1, 0);
  const start = startOfWeek(first);
  const days: Date[] = [];
  for (let x = start; x <= last || days.length % 7; x = addDays(x, 1)) days.push(x);
  return days;
}

/** All-day events first, then timed events by start, for one local day. */
export function eventsOn(events: CalEvent[], d: Date): CalEvent[] {
  return [
    ...allDayOn(events, d),
    ...timedOn(events, d).sort((a, b) => (a.start < b.start ? -1 : 1)),
  ];
}

/** "Friday 4 December 2026" / "ศุกร์ 4 ธันวาคม 2026" (as in demo.html). */
export function dayTitle(d: Date): string {
  return `${weekdayLong(d)} ${d.getDate()} ${monthLong(d)} ${d.getFullYear()}`;
}

export function hhmm(iso: string): string {
  const d = new Date(iso);
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

export function timeRange(e: CalEvent): string {
  return e.allDay ? t('All day', 'ทั้งวัน') : `${hhmm(e.start)}–${hhmm(e.end)}`;
}

/** Timed events overlapping the local day of `d`. */
export function timedOn(events: CalEvent[], d: Date): CalEvent[] {
  const from = startOfDay(d).getTime();
  const to = addDays(startOfDay(d), 1).getTime();
  return events.filter((e) => !e.allDay && Date.parse(e.start) < to && Date.parse(e.end) > from);
}

/** All-day events covering the local day of `d` (end date is exclusive). */
export function allDayOn(events: CalEvent[], d: Date): CalEvent[] {
  const k = dayKey(d);
  return events.filter((e) => e.allDay && e.start <= k && e.end > k);
}

export interface Placed {
  ev: CalEvent;
  /** Minutes from midnight (clamped to the day). */
  top: number;
  height: number;
  lane: number;
  lanes: number;
}

/** Side-by-side lanes for overlapping events (greedy, per overlap cluster). */
export function layoutDay(events: CalEvent[], d: Date): Placed[] {
  const day0 = startOfDay(d).getTime();
  const items = timedOn(events, d)
    .map((ev) => {
      const s = Math.max(0, (Date.parse(ev.start) - day0) / 60_000);
      const e = Math.min(1440, (Date.parse(ev.end) - day0) / 60_000);
      return { ev, top: s, height: Math.max(15, e - s), lane: 0, lanes: 1 };
    })
    .sort((a, b) => a.top - b.top || b.height - a.height);
  let cluster: Placed[] = [];
  let clusterEnd = -1;
  const flush = () => {
    const n = Math.max(1, ...cluster.map((p) => p.lane + 1));
    for (const p of cluster) p.lanes = n;
    cluster = [];
  };
  for (const it of items) {
    if (it.top >= clusterEnd) {
      flush();
      clusterEnd = -1;
    }
    const used = new Set(cluster.filter((p) => p.top + p.height > it.top).map((p) => p.lane));
    let lane = 0;
    while (used.has(lane)) lane++;
    it.lane = lane;
    cluster.push(it);
    clusterEnd = Math.max(clusterEnd, it.top + it.height);
  }
  flush();
  return items;
}

/** Hours to draw: 08–19 by default, widened to fit the day's events. */
export function hourRange(placed: Placed[]): [number, number] {
  let from = 8;
  let to = 19;
  for (const p of placed) {
    from = Math.min(from, Math.floor(p.top / 60));
    to = Math.max(to, Math.ceil((p.top + p.height) / 60));
  }
  return [from, Math.min(24, to)];
}

/** An attendee's response in the UI language (unknown values as they are). */
export function responseLabel(status: string): string {
  switch (status) {
    case 'accepted':
      return t('Accepted', 'ตอบรับ');
    case 'declined':
      return t('Declined', 'ปฏิเสธ');
    case 'tentative':
      return t('Maybe', 'อาจเข้าร่วม');
    case 'needsAction':
      return t('No reply yet', 'ยังไม่ตอบ');
    default:
      return status;
  }
}

export function attendeeSummary(e: CalEvent): string {
  if (!e.attendees.length) return '';
  const yes = e.attendees.filter((a) => a.status === 'accepted').length;
  const n = e.attendees.length;
  return t(
    `${n === 1 ? '1 guest' : `${n} guests`} · ${yes} accepted`,
    `ผู้เข้าร่วม ${n} คน · ตอบรับแล้ว ${yes}`,
  );
}

export { dueForReminder } from '@devhub/shared';
