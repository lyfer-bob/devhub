import { describe, expect, it, vi } from 'vitest';
import { toast, useToasts } from './toast';

describe('toast', () => {
  it('shows at most 3 and auto-dismisses', () => {
    vi.useFakeTimers();
    for (let i = 0; i < 5; i++) toast(`m${i}`);
    expect(useToasts.getState().items.map((t) => t.message)).toEqual(['m2', 'm3', 'm4']);
    vi.advanceTimersByTime(2300);
    expect(useToasts.getState().items).toEqual([]);
    vi.useRealTimers();
  });
});
