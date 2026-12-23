import { describe, expect, it } from 'vitest';
import { around, earlier, later, MAX_ROWS, newest, type Stretch } from './rows';

const size = (s: Stretch, n: number) => (s.to ?? n) - s.from;

describe('rows of a long chat on the page', () => {
  it('starts with the newest, and drops old ones in steps', () => {
    expect(newest(5)).toEqual({ from: 0, to: null });
    expect(newest(1500)).toEqual({ from: 1400, to: null });
    expect(newest(1549)).toEqual({ from: 1400, to: null });
    expect(newest(1550)).toEqual({ from: 1450, to: null });
  });

  it('never holds more than the most, all the way up and down again', () => {
    const n = 5000;
    let s = newest(n);
    const seen = [s];
    while (s.from > 0) seen.push((s = earlier(s, n)));
    expect(s).toEqual({ from: 0, to: MAX_ROWS });
    while (s.to !== null) seen.push((s = later(s, n)));
    expect(s.from).toBe(n - MAX_ROWS);
    expect(Math.max(...seen.map((x) => size(x, n)))).toBe(MAX_ROWS);
  });

  it('goes to any row', () => {
    for (const i of [0, 1, 29, 30, 2500, 4969, 4999]) {
      const s = around(i, 5000);
      expect(s.from).toBeLessThanOrEqual(i);
      expect(s.to ?? 5000).toBeGreaterThan(i);
      expect(size(s, 5000)).toBe(60);
    }
    expect(around(2, 10)).toEqual({ from: 0, to: null });
  });
});
