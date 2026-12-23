import { expect, test } from 'vitest';
import { findTasks, PICK_LIMIT } from './findTasks';

const task = (n: number, title: string, projectName = 'Acme') => ({
  pageId: `p${n}`,
  taskId: `DEV-${n}`,
  title,
  projectName,
  projectCode: 'A1',
});

test('finds tasks by any part of the ID, title or project, in order', () => {
  const list = [task(1, 'Login page'), task(2, 'Fix login'), task(3, 'Report', 'Northwind')];
  const ids = (q: string) => findTasks(list, q).map((x) => x.taskId);
  expect(ids('')).toEqual(['DEV-1', 'DEV-2', 'DEV-3']);
  expect(ids('LOGIN')).toEqual(['DEV-1', 'DEV-2']);
  expect(ids('login  fix')).toEqual(['DEV-2']);
  expect(ids('dev-3')).toEqual(['DEV-3']);
  expect(ids('northwind report')).toEqual(['DEV-3']);
  expect(ids('nothing')).toEqual([]);
});

test('never returns more rows than can be read', () => {
  const list = Array.from({ length: 11_000 }, (_, i) => task(i, 'Same'));
  expect(findTasks(list, 'same')).toHaveLength(PICK_LIMIT);
});
