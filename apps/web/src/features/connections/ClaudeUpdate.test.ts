import { expect, test } from 'vitest';
import { updateText } from './ClaudeUpdate';

const base = { version: '2.1.357', from: null, message: null, at: null };

test('says how the last update went', () => {
  const at = new Date().toISOString();
  expect(updateText({ ...base, state: 'idle' })).toBe('Not checked yet');
  expect(updateText({ ...base, state: 'running' })).toContain('Checking');
  expect(updateText({ ...base, state: 'current', at })).toMatch(/^Up to date · /);
  expect(updateText({ ...base, state: 'updated', from: '2.1.348', at })).toContain('2.1.348');
  expect(updateText({ ...base, state: 'failed', message: 'No network' })).toContain('No network');
});
