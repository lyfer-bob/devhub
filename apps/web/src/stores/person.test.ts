import { afterEach, describe, expect, it, vi } from 'vitest';
import type { PersonFilter } from '@devhub/shared';

const patch = vi.hoisted(() => vi.fn((_: { personFilter: unknown }) => Promise.resolve()));
vi.mock('../lib/api', () => ({ api: { patchSettings: patch } }));

import { choiceOf, personParam, usePerson } from './person';

const sam = { id: 'u-1', name: 'Sam' };
const kim = { id: 'u-2', name: 'Kim' };
const on = (scope: 'tasks' | 'points') => personParam(choiceOf(usePerson.getState().filter, scope));

afterEach(() => patch.mockClear());

describe('person filter', () => {
  it('starts without anyone, and takes over what the core saved', () => {
    expect([on('tasks'), on('points')]).toEqual(['', '']);
    const saved: PersonFilter = { all: sam, pages: { points: null } };
    usePerson.getState().adopt(saved);
    expect([on('tasks'), on('points')]).toEqual(['u-1', 'everyone']);
    expect(patch).not.toHaveBeenCalled();
  });

  it('one person for every page, another on one page, and back', async () => {
    const s = usePerson.getState();
    s.pickAll(sam);
    s.pickPage('points', kim);
    expect([on('tasks'), on('points')]).toEqual(['u-1', 'u-2']);
    s.follow('points');
    expect([on('tasks'), on('points')]).toEqual(['u-1', 'u-1']);
    s.pickPage('points', kim);
    // Picking for every page really is every page.
    s.pickAll(null);
    expect([on('tasks'), on('points')]).toEqual(['everyone', 'everyone']);
    await vi.waitFor(() => expect(patch).toHaveBeenCalledTimes(5));
    expect(patch.mock.lastCall![0]).toEqual({ personFilter: { all: null, pages: {} } });
  });

  it('a late answer from the core does not undo a click', () => {
    usePerson.getState().pickAll(kim);
    usePerson.getState().adopt({ pages: {} });
    expect(on('tasks')).toBe('u-2');
  });
});
