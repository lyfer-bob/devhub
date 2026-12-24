import { setLang } from '@devhub/shared';
import { afterEach, describe, expect, it } from 'vitest';
import { isFolded, summarize, type ToolItem } from './tools';

let n = 0;
const tool = (name: string, input = {}, more: Partial<ToolItem> = {}): ToolItem => ({
  kind: 'tool',
  id: `t${n++}`,
  name,
  input,
  status: 'ok',
  ...more,
});
const edit = (file_path: string, lines: [number, number], more = {}) =>
  tool('Edit', { file_path }, { lines, ...more });

afterEach(() => setLang('en'));

describe('one line for the tool calls in a row', () => {
  it('counts commands, and files only once', () => {
    expect(summarize([tool('Bash')]).text).toBe('Ran a command');
    const s = summarize([
      edit('/a/mod.rs', [3, 1]),
      edit('/a/mod.rs', [2, 0]),
      tool('Bash'),
      tool('Bash'),
      tool('Read', { file_path: 'C:\\x\\view.png' }),
      tool('mcp__x__constructor'),
      tool('constructor'),
    ]);
    expect(s).toMatchObject({ added: 5, removed: 1, failed: 0, denied: 0, running: undefined });
    expect(s.text).toBe('Edited mod.rs, ran 2 commands, read view.png, used 2 tools');
    setLang('th');
    expect(summarize([tool('Bash'), edit('a', [1, 1]), edit('b', [1, 1])]).text).toBe(
      'รัน 1 คำสั่ง, แก้ 2 ไฟล์',
    );
  });

  it('says what failed, was denied or is going on, and never that it was done', () => {
    const running = tool('Bash', { command: 'pnpm test' }, { status: 'running' });
    const s = summarize([
      tool('Bash', {}, { status: 'error' }),
      edit('a.ts', [9, 9], { status: 'error' }),
      edit('b.ts', [9, 9], { status: 'denied' }),
      running,
    ]);
    expect(s).toEqual({
      text: 'Ran a command',
      added: 0,
      removed: 0,
      failed: 2,
      denied: 1,
      running,
    });
    expect(summarize([edit('b.ts', [9, 9], { status: 'denied' })]).text).toBe('');
  });

  it('takes odd input, and leaves questions in the chat', () => {
    expect(summarize([tool('Read', { file_path: 5 })]).text).toBe('Read a file');
    expect(isFolded(tool('AskUserQuestion'))).toBe(false);
    expect(isFolded(tool('Bash'))).toBe(true);
    expect(isFolded(undefined)).toBe(false);
  });
});
