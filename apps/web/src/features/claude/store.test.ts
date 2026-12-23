import { beforeEach, describe, expect, it } from 'vitest';
import type { ChatItem, RunInfo } from '@devhub/shared';
import { fullPath } from './openLinks';
import { draftKey, savedDrafts, useClaude } from './store';

const run = (over: Partial<RunInfo>): RunInfo =>
  ({ id: 'r1', projectId: 1, sessionId: null, state: 'starting', ...over }) as RunInfo;

describe('drafts', () => {
  beforeEach(() =>
    useClaude.setState({ drafts: {}, runs: {}, projectId: 1, sessionId: null, runId: null }),
  );
  const type = (key: string, text: string) =>
    useClaude.getState().setDraft(key, (d) => ({ ...d, text }));

  it('keeps one per session and drops empty ones', () => {
    type('a', 'one');
    type('b', 'two');
    type('a', '');
    expect(Object.keys(useClaude.getState().drafts)).toEqual(['b']);
  });

  it('follows a new session when it gets its id', () => {
    useClaude.getState().startedRun(run({}), []);
    type(draftKey(1, null), 'typed while it starts');
    useClaude.getState().onEvent({ type: 'claude.run', run: run({ sessionId: 's1' }) });
    const { drafts, sessionId } = useClaude.getState();
    expect(sessionId).toBe('s1');
    expect(drafts['s1']?.text).toBe('typed while it starts');
    expect(drafts[draftKey(1, null)]).toBeUndefined();
  });

  it('never writes secrets to disk, and keeps the newest 50', () => {
    const d = (text: string) => ({ text, files: [] });
    const fake = ['sk', 'ant', 'x'.repeat(20)].join('-');
    expect(savedDrafts({ a: d('hello'), b: d(`use ${fake}`), c: d('password = hunter2') })).toEqual(
      { a: d('hello') },
    );
    const many = Object.fromEntries(Array.from({ length: 60 }, (_, i) => [`s${i}`, d('x')]));
    expect(Object.keys(savedDrafts(many))).toHaveLength(50);
    expect(savedDrafts(many)['s59']).toBeDefined();
  });
});

it('finds the folder of a file Claude worked on', () => {
  const items = [
    { kind: 'tool', id: 't', name: 'Edit', status: 'ok', input: { file_path: '/p/docs/TASK.md' } },
  ] as unknown as ChatItem[];
  expect(fullPath('TASK.md:4', items)).toBe('/p/docs/TASK.md:4');
  expect(fullPath('src/TASK.md', items)).toBe('src/TASK.md');
  expect(fullPath('other.md', items)).toBe('other.md');
});
