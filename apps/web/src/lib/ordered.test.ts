import { describe, expect, it } from 'vitest';
import { ordered } from './ordered';

const later = <T>(ms: number, v: T, fail = false) =>
  new Promise<T>((res, rej) => setTimeout(() => (fail ? rej(new Error('x')) : res(v)), ms));

describe('ordered writes', () => {
  it('runs writes to one key one after another, even after a failure', async () => {
    const log: string[] = [];
    const a = ordered('PUT /tasks/filter', async () => {
      await later(30, 0);
      log.push('a');
    });
    const b = ordered('PUT /tasks/filter', async () => {
      await later(0, 0, true);
    });
    const c = ordered('PUT /tasks/filter', async () => {
      log.push('c');
      return 'c';
    });
    await a;
    await expect(b).rejects.toThrow();
    expect(await c).toBe('c');
    expect(log).toEqual(['a', 'c']);
  });

  it('does not hold back other keys', async () => {
    const log: string[] = [];
    const slow = ordered('PUT /a', async () => {
      await later(30, 0);
      log.push('a');
    });
    await ordered('PUT /b', async () => {
      log.push('b');
    });
    await slow;
    expect(log).toEqual(['b', 'a']);
  });
});
