import { describe, expect, it } from 'vitest';
import { pageForPath } from './useCurrentPage';

describe('pageForPath', () => {
  it('maps paths to pages and falls back to Home', () => {
    expect(pageForPath('/').id).toBe('home');
    expect(pageForPath('/git').id).toBe('git');
    expect(pageForPath('/connections/').id).toBe('connections');
    expect(pageForPath('/nope').id).toBe('home');
  });
});
