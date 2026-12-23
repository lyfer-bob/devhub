import { describe, expect, it } from 'vitest';
import { sprintOf } from './timesheet.ts';

// The sums themselves are tested in the core (`dashboard/rules.rs`).

describe('points', () => {
  it('finds the sprint of a day', () => {
    expect(sprintOf('2026-12-04')).toEqual({ number: 24, start: '2026-11-30', end: '2026-12-13' });
    expect(sprintOf('2026-12-14').number).toBe(25);
    expect(sprintOf('2026-11-29')).toMatchObject({ number: 23, start: '2026-11-16' });
  });
});
