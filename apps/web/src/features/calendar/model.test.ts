import { describe, expect, it } from 'vitest';
import { setLang, type CalEvent } from '@devhub/shared';
import {
  addMonths,
  allDayOn,
  dayTitle,
  eventsOn,
  dueForReminder,
  hourRange,
  layoutDay,
  monthGrid,
  monthTitle,
  startOfWeek,
  timedOn,
  weekdayShort,
} from './model';

const local = (h: number, m = 0, day = 4) => new Date(2026, 11, day, h, m).toISOString();
function ev(id: string, s: string, e: string, extra: Partial<CalEvent> = {}): CalEvent {
  return {
    id,
    title: id,
    start: s,
    end: e,
    allDay: false,
    location: null,
    description: '',
    meetUrl: null,
    htmlLink: null,
    attendees: [],
    myStatus: null,
    attachments: [],
    ...extra,
  };
}

const day = new Date(2026, 11, 4, 12);

describe('calendar model', () => {
  it('formats the day like demo.html', () => {
    expect(dayTitle(day)).toBe('Friday 4 December 2026');
    setLang('th');
    try {
      expect(dayTitle(day)).toBe('ศุกร์ 4 ธันวาคม 2026');
      expect(weekdayShort(day)).toBe('ศ.');
    } finally {
      setLang('en');
    }
    expect(weekdayShort(day)).toBe('Fri');
    expect(startOfWeek(day).getDate()).toBe(30); // Monday 30 Nov
  });

  it('separates timed and all-day events per local day', () => {
    const list = [
      ev('a', local(9), local(10)),
      ev('b', local(9, 0, 5), local(10, 0, 5)),
      ev('h', '2026-12-04', '2026-12-05', { allDay: true }),
    ];
    expect(timedOn(list, day).map((e) => e.id)).toEqual(['a']);
    expect(allDayOn(list, day).map((e) => e.id)).toEqual(['h']);
    expect(allDayOn(list, new Date(2026, 11, 5)).map((e) => e.id)).toEqual([]);
  });

  it('puts overlapping events side by side', () => {
    const placed = layoutDay(
      [
        ev('a', local(9), local(10)),
        ev('b', local(9, 30), local(10, 30)),
        ev('c', local(11), local(12)),
      ],
      day,
    );
    const by = Object.fromEntries(placed.map((p) => [p.ev.id, p]));
    expect([by.a!.lane, by.b!.lane, by.a!.lanes]).toEqual([0, 1, 2]);
    expect([by.c!.lane, by.c!.lanes]).toEqual([0, 1]);
    expect(by.a!.top).toBe(540);
    expect(hourRange(placed)).toEqual([8, 19]);
    expect(hourRange(layoutDay([ev('x', local(6), local(7))], day))[0]).toBe(6);
  });

  it('fires a reminder once, 5 minutes ahead, never for declined meetings', () => {
    const now = Date.parse(local(13, 56));
    const list = [
      ev('soon', local(14), local(15)),
      ev('later', local(16), local(17)),
      ev('no', local(14), local(15), { myStatus: 'declined' }),
    ];
    const fired = new Set<string>();
    expect(dueForReminder(list, now, fired).map((e) => e.id)).toEqual(['soon']);
    fired.add('soon');
    expect(dueForReminder(list, now, fired)).toEqual([]);
  });
});

describe('month view', () => {
  it('covers whole Monday-first weeks of the month', () => {
    const days = monthGrid(new Date(2026, 11, 15)); // December 2026: Tue 1 – Thu 31
    expect(days).toHaveLength(35);
    expect(days[0]!.getDay()).toBe(1);
    expect(days[0]!.getDate()).toBe(30); // Mon 30 Nov
    expect(days.at(-1)!.getDate()).toBe(3); // Sun 3 Jan
    expect(monthGrid(new Date(2027, 1, 1))).toHaveLength(28); // Feb 2027 starts on Monday
  });
  it('moves by months and titles in the UI language', () => {
    expect(monthTitle(addMonths(new Date(2026, 11, 31), 1))).toBe('January 2027');
    setLang('th');
    try {
      expect(monthTitle(addMonths(new Date(2026, 11, 31), 1))).toBe('มกราคม 2027');
    } finally {
      setLang('en');
    }
    expect(addMonths(new Date(2026, 2, 31), -1).getMonth()).toBe(1);
  });
  it('lists all-day events first, then timed by start', () => {
    const list = eventsOn(
      [
        ev('late', local(15), local(16)),
        ev('early', local(9), local(10)),
        ev('leave', '2026-12-04', '2026-12-05', { allDay: true }),
        ev('other', local(9, 0, 5), local(10, 0, 5)),
      ],
      new Date(2026, 11, 4),
    );
    expect(list.map((e) => e.id)).toEqual(['leave', 'early', 'late']);
  });
});
