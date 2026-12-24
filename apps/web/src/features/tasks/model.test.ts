import { describe, expect, it } from 'vitest';
import type { PropertyMeta, Task, TaskBoard } from '@devhub/shared';
import {
  columns,
  fields,
  guessMapping,
  homeTasks,
  isDone,
  knownPeople,
  matches,
  monthGrid,
  safeNotionUrl,
  sortTasks,
  withProp,
} from './model';

const STATUS: PropertyMeta = {
  id: 's',
  name: 'Status',
  type: 'status',
  options: [
    { id: 'todo', name: 'Not started', color: 'default' },
    { id: 'doing', name: 'In progress', color: 'blue' },
    { id: 'done', name: 'Done', color: 'green' },
  ],
  groups: [
    { name: 'To-do', optionIds: ['todo'] },
    { name: 'In progress', optionIds: ['doing'] },
    { name: 'Complete', optionIds: ['done'] },
  ],
};

function task(id: string, title: string, status: string | null, extra: Task['props'] = {}): Task {
  const opt = STATUS.options!.find((o) => o.id === status) ?? null;
  return {
    id,
    url: '',
    title,
    lastEdited: '2026-12-01T00:00:00.000Z',
    props: { t: { type: 'title', text: title }, s: { type: 'status', option: opt }, ...extra },
  };
}

const board: TaskBoard = {
  mapping: {
    tasks: {
      dataSourceId: 'ds',
      title: 't',
      status: 's',
      assignee: 'a',
      due: 'd',
      project: 'p',
      difficulty: null,
      taskId: 'i',
    },
    projects: 'pds',
    leave: null,
    ot: null,
  },
  schema: [STATUS],
  tasks: [
    task('1', 'Beta', 'doing', {
      i: { type: 'unique_id', text: 'DEV-10' },
      d: { type: 'date', date: { start: '2026-12-08', end: null } },
      p: { type: 'relation', ids: ['p1'] },
      a: { type: 'people', people: [{ id: 'u1', name: 'Ann' }] },
    }),
    task('2', 'Alpha', 'todo', { i: { type: 'unique_id', text: 'DEV-9' } }),
    task('3', 'Gamma', null),
  ],
  projects: [{ id: 'p1', title: 'Portal' }],
  links: [],
  lockedOptionIds: [],
  filter: null,
  related: [],
  relatedSchemas: {},
  rev: 1,
  syncedAt: null,
  syncing: false,
  error: null,
};

describe('tasks model', () => {
  it('groups tasks into status columns, with a no-status column when needed', () => {
    const cols = columns(board, board.tasks);
    expect(cols.map((c) => [c.name, c.tasks.length])).toEqual([
      ['Not started', 1],
      ['In progress', 1],
      ['Done', 0],
      ['No status', 1],
    ]);
  });

  it('hides empty columns while a filter is on', () => {
    const f = {
      ...board,
      filter: { on: true, conds: [{ kind: 'checked' as const, propId: 'x', value: true }] },
    };
    expect(columns(f, board.tasks).map((c) => c.name)).toEqual([
      'Not started',
      'In progress',
      'No status',
    ]);
    expect(columns({ ...f, filter: { ...f.filter, on: false } }, board.tasks)).toHaveLength(4);
  });

  it('reads mapped fields', () => {
    const f = fields(board.tasks[0]!, board.mapping!, board.projects);
    expect(f).toMatchObject({ id: 'DEV-10', due: '2026-12-08', projectLabel: 'Portal' });
    expect(f.people[0]!.name).toBe('Ann');
    expect(knownPeople(board.tasks)).toEqual([{ id: 'u1', name: 'Ann' }]);
  });

  it('sorts by numeric id and by status order', () => {
    const m = board.mapping!;
    expect(sortTasks(board.tasks, 'id', 1, m, board).map((t) => t.title)).toEqual([
      'Gamma',
      'Alpha',
      'Beta',
    ]);
    expect(sortTasks(board.tasks, 'status', 1, m, board).map((t) => t.title)).toEqual([
      'Alpha',
      'Beta',
      'Gamma',
    ]);
    expect(sortTasks(board.tasks, 'title', -1, m, board)[0]!.title).toBe('Gamma');
  });

  it('searches titles and property text', () => {
    expect(matches(board.tasks[0]!, 'dev-10')).toBe(true);
    expect(matches(board.tasks[0]!, 'ann')).toBe(true);
    expect(matches(board.tasks[1]!, 'ann')).toBe(false);
  });

  it('applies an optimistic edit', () => {
    const next = withProp(board, '2', 's', { type: 'status', option: STATUS.options![2]! });
    expect(columns(next, next.tasks).find((c) => c.name === 'Done')!.tasks).toHaveLength(1);
    expect(board.tasks[1]!.props.s).toMatchObject({ option: { id: 'todo' } }); // not mutated
    expect(isDone(STATUS, 'done')).toBe(true);
    expect(isDone(STATUS, 'doing')).toBe(false);
  });

  it('builds a Monday-first month grid', () => {
    const g = monthGrid(2026, 11); // December 2026 starts on a Tuesday
    expect(g).toHaveLength(42);
    expect(g[0]).toBe('2026-11-30');
    expect(g[1]).toBe('2026-12-01');
  });

  it('guesses a mapping from property names and types', () => {
    const schema: PropertyMeta[] = [
      { id: 'n', name: 'Name', type: 'title' },
      STATUS,
      { id: 'c', name: 'Created', type: 'date' },
      { id: 'd', name: 'Due date', type: 'date' },
      { id: 'r', name: 'Project', type: 'relation', relationTo: 'pds' },
      { id: 'x', name: 'Difficulty', type: 'select', options: [] },
      { id: 'u', name: 'ID', type: 'unique_id' },
      { id: 'o', name: 'Owner', type: 'people' },
    ];
    expect(guessMapping('ds', schema, 'pds')).toEqual({
      dataSourceId: 'ds',
      title: 'n',
      status: 's',
      assignee: 'o',
      due: 'd',
      project: 'r',
      difficulty: 'x',
      taskId: 'u',
    });
  });

  it('only opens https Notion links', () => {
    expect(safeNotionUrl('https://www.notion.so/abc')).toBe('https://www.notion.so/abc');
    expect(safeNotionUrl('javascript:alert(1)')).toBeNull();
    expect(safeNotionUrl('https://evil.example/notion.so')).toBeNull();
  });

  it("home lists only the filter's tasks in progress, else the backlog to start", () => {
    const mine = {
      on: true,
      conds: [{ kind: 'person' as const, propId: 'a', userIds: ['u1'] }],
    };
    const ann = { a: { type: 'people' as const, people: [{ id: 'u1', name: 'Ann' }] } };
    const bob = { a: { type: 'people' as const, people: [{ id: 'u2', name: 'Bob' }] } };
    const b = {
      ...board,
      filter: mine,
      tasks: [
        task('1', 'Mine doing', 'doing', ann),
        task('2', 'Bob doing', 'doing', bob),
        task('3', 'Mine todo', 'todo', ann),
        task('4', 'Mine done', 'done', ann),
      ],
    };
    expect(homeTasks(b)).toEqual({ active: [b.tasks[0]], backlog: false });
    // Nothing of mine in progress: my to-do tasks to start on, never Bob's.
    const idle = { ...b, tasks: b.tasks.filter((t) => t.id !== '1') };
    expect(homeTasks(idle)).toEqual({ active: [idle.tasks[1]], backlog: true });
    expect(homeTasks({ ...idle, tasks: [idle.tasks[0]!] })).toEqual({ active: [], backlog: false });
  });
});
