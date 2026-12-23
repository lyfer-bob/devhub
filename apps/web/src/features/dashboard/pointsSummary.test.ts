import { describe, expect, it } from 'vitest';
import { setLang, type PointsResponse } from '@devhub/shared';
import { pointsSummary } from './DashboardPage';

const base = {
  person: null,
  own: true,
  wholeTeam: false,
  sprint: { number: 103, start: '2026-12-07', end: '2026-12-18' },
  isCurrent: true,
  tasks: [
    {
      pageId: 'a',
      taskId: 'DEV-1',
      title: 'A',
      sprint: 103,
      hours: 8,
      days: 1,
      difficulty: { value: 3, source: 'default', why: '' },
      points: 1.5,
      why: [],
    },
    {
      pageId: 'b',
      taskId: 'DEV-2',
      title: 'B',
      sprint: 103,
      hours: 2,
      days: 1,
      difficulty: { value: 3, source: 'default', why: '' },
      points: 0.5,
      why: [],
    },
  ],
  total: 2,
  capacity: {
    points: 2,
    normal: 2,
    ot: 0,
    soFar: 2,
    daysSoFar: 1,
    halfDaysSoFar: 0,
    fullDays: 1,
    halfDays: 0,
    leaveDays: 0,
    holidays: 0,
    bdDays: 1,
  },
  totalTasks: 2,
  history: [],
  config: {},
  breakdown: [],
};
const make = (x: object) => ({ ...base, ...x }) as unknown as PointsResponse;

describe('pointsSummary', () => {
  it('lists the tasks, then what was done on Break Down days (no points)', () => {
    const p = make({
      breakdown: [
        {
          date: '2026-12-08',
          label: 'BD Northwind',
          tasks: [{ pageId: 'a', taskId: 'DEV-1', title: 'A' }],
        },
        { date: '2026-12-15', label: 'BD', tasks: [] },
      ],
    });
    expect(pointsSummary(p)).toBe(
      [
        'Sprint 103 (total 2 points)',
        '',
        'DEV-1  1.5  points',
        'DEV-2  0.5  points',
        '',
        'Break Down days (no points):',
        '08/12: DEV-1',
        '15/12: no tasks',
      ].join('\n'),
    );
    setLang('th');
    try {
      expect(pointsSummary(p)).toBe(
        [
          'Sprint 103 (รวม 2 point)',
          '',
          'DEV-1  1.5  point',
          'DEV-2  0.5  point',
          '',
          'วัน Break Down (ไม่นับ point):',
          '08/12: DEV-1',
          '15/12: ไม่มี task',
        ].join('\n'),
      );
    } finally {
      setLang('en');
    }
  });

  it('adds nothing when there was no Break Down day', () => {
    expect(pointsSummary(make({}))).not.toContain('Break Down');
  });

  it('names the person when they are not the user', () => {
    const person = { id: 'u-2', name: 'Sam' };
    expect(pointsSummary(make({ person, own: false }))).toMatch(
      /^Sprint 103 · Sam \(total 2 points\)/,
    );
    expect(pointsSummary(make({ person, own: true }))).toMatch(/^Sprint 103 \(total 2 points\)/);
  });
});
