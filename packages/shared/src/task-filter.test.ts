import { describe, expect, it } from 'vitest';
import { passesFilter, withPerson, type TaskFilter } from './task-filter.ts';
import type { Task } from './tasks.ts';

const task = (props: Task['props']): Task => ({
  id: 't',
  url: '',
  title: 'x',
  lastEdited: '',
  props,
});
const opt = (id: string) => ({ id, name: id, color: 'default' });

const mine = task({
  ready: { type: 'checkbox', checkbox: true },
  status: { type: 'status', option: opt('develop') },
  who: { type: 'people', people: [{ id: 'me', name: 'Me' }] },
  sprint: { type: 'relation', ids: ['s103'] },
});
const related = new Map([
  ['s103', { props: { st: { type: 'status' as const, option: opt('current') } } }],
  ['s102', { props: { st: { type: 'status' as const, option: opt('past') } } }],
]);
const view: TaskFilter = {
  on: true,
  conds: [
    { kind: 'checked', propId: 'ready', value: true },
    { kind: 'option', propId: 'status', optionIds: ['backlog', 'develop'] },
    { kind: 'person', propId: 'who', userIds: ['me'] },
    { kind: 'related', propId: 'sprint', targetPropId: 'st', optionIds: ['current'] },
  ],
};

describe('passesFilter', () => {
  it('passes when every condition matches (Sprint board view)', () => {
    expect(passesFilter(mine, view, related)).toBe(true);
  });
  it('fails on any one condition', () => {
    const p = mine.props;
    expect(
      passesFilter(task({ ...p, ready: { type: 'checkbox', checkbox: false } }), view, related),
    ).toBe(false);
    expect(
      passesFilter(
        task({ ...p, status: { type: 'status', option: opt('production') } }),
        view,
        related,
      ),
    ).toBe(false);
    expect(
      passesFilter(
        task({ ...p, who: { type: 'people', people: [{ id: 'x', name: 'X' }] } }),
        view,
        related,
      ),
    ).toBe(false);
    expect(
      passesFilter(task({ ...p, sprint: { type: 'relation', ids: ['s102'] } }), view, related),
    ).toBe(false);
    expect(passesFilter(task({ ...p, sprint: { type: 'relation', ids: [] } }), view, related)).toBe(
      false,
    );
    expect(
      passesFilter(task({ ...p, sprint: { type: 'relation', ids: ['unknown'] } }), view, related),
    ).toBe(false);
  });
  it('off, missing or empty conditions let everything through', () => {
    const other = task({});
    expect(passesFilter(other, null)).toBe(true);
    expect(passesFilter(other, { ...view, on: false })).toBe(true);
    expect(
      passesFilter(other, {
        on: true,
        conds: [{ kind: 'option', propId: 'status', optionIds: [] }],
      }),
    ).toBe(true);
    expect(passesFilter(other, view, related)).toBe(false);
  });
});

describe('withPerson', () => {
  const filter: TaskFilter = {
    on: true,
    conds: [
      { kind: 'checked', propId: 'ready', value: true },
      { kind: 'person', propId: 'who', userIds: ['me', 'sam'] },
      { kind: 'person', propId: 'reviewer', userIds: ['kim'] },
    ],
  };

  it('keeps the filter as it is until somebody is picked', () => {
    expect(withPerson(filter, 'who', undefined)).toBe(filter);
    expect(withPerson(null, 'who', undefined)).toBeNull();
    expect(withPerson(filter, null, { id: 'sam' })).toBe(filter); // no people property mapped
  });

  it('puts the person in place of its own assignee condition, never both', () => {
    expect(withPerson(filter, 'who', { id: 'sam' })).toEqual({
      on: true,
      conds: [
        { kind: 'person', propId: 'who', userIds: ['sam'] },
        filter.conds[0],
        filter.conds[2],
      ],
    });
    expect(withPerson(filter, 'who', null)?.conds).toEqual([filter.conds[0], filter.conds[2]]);
  });

  it('works with the filter turned off, or none', () => {
    const only = { on: true, conds: [{ kind: 'person', propId: 'who', userIds: ['sam'] }] };
    expect(withPerson({ ...filter, on: false }, 'who', { id: 'sam' })).toEqual(only);
    expect(withPerson(null, 'who', { id: 'sam' })).toEqual(only);
    expect(passesFilter(mine, withPerson(null, 'who', { id: 'sam' }), related)).toBe(false);
    expect(passesFilter(mine, withPerson(null, 'who', { id: 'me' }), related)).toBe(true);
  });
});
