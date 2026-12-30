import { describe, expect, it } from 'vitest';
import { RECENT, fmtElapsed, groupSessions, questionSummary, modelView, sumUsage } from './util';

it('fmtElapsed', () => {
  expect([-5, 8_900, 60_000, 478_000, 3_720_000].map(fmtElapsed)).toEqual([
    '0s',
    '8s',
    '1m 00s',
    '7m 58s',
    '1h 02m',
  ]);
});

it('sumUsage adds tokens, but the cost of a run already covers the whole session', () => {
  const u = (n: number, costUsd: number | null) => ({
    inputTokens: n,
    outputTokens: n,
    cacheReadTokens: n,
    costUsd,
  });
  expect(sumUsage(u(1, 2), u(3, 2.5))).toEqual(u(4, 2.5));
  // Before the run's first reply its cost is still 0.
  expect(sumUsage(u(1, 2), u(0, 0)).costUsd).toBe(2);
  expect(sumUsage(u(1, null), u(0, null)).costUsd).toBeNull();
});

describe('groupSessions', () => {
  const list = (n: number) => Array.from({ length: n }, (_, i) => ({ id: `s${i}` }));
  const ids = (l: { id: string }[]) => l.map((s) => s.id).join(' ');
  const no = () => false;
  it('folds finished tasks and all but the newest others', () => {
    const g = groupSessions(list(14), (s) => s.id === 's1' || s.id === 's12', no);
    expect(ids(g.done)).toBe('s1 s12');
    // Finished ones take no room from the others.
    expect(ids(g.recent)).toBe('s0 s2 s3 s4 s5 s6 s7 s8');
    expect(ids(g.older)).toBe('s9 s10 s11 s13');
  });
  it('keeps what is open or running in sight, in its place', () => {
    const g = groupSessions(
      list(14),
      (s) => s.id === 's1',
      (s) => s.id === 's1' || s.id === 's13',
    );
    expect(g.done).toEqual([]);
    expect(ids(g.recent)).toBe('s0 s1 s2 s3 s4 s5 s6 s7 s8 s13');
  });
  it('folds nothing for one or two, and loses none', () => {
    expect(groupSessions(list(RECENT + 2), no, no)).toEqual({
      recent: list(RECENT + 2),
      done: [],
      older: [],
    });
    for (let n = 0; n < 30; n++) {
      const g = groupSessions(
        list(n),
        (s) => s.id.endsWith('3'),
        (s) => s.id === 's23',
      );
      expect(g.recent.length + g.done.length + g.older.length).toBe(n);
    }
  });
});

describe('questionSummary', () => {
  const input = { questions: [{ question: 'ตัด branch จาก base ไหน?' }, { question: 'test?' }] };
  it('shows the answers once given', () => {
    const r =
      'User has answered your questions: "ตัด branch จาก base ไหน?"="release-2.4 (Recommended)", "test?"="Unit, Integration". You can now continue';
    expect(questionSummary(input, r)).toBe('→ release-2.4 · Unit, Integration');
  });
  it('shows the question before that', () => {
    expect(questionSummary(input)).toBe('ตัด branch จาก base ไหน?');
    expect(questionSummary(input, 'interrupted')).toBe('ตัด branch จาก base ไหน?');
    expect(questionSummary({})).toBe('');
  });
});

describe('modelView', () => {
  const m = (value: string, id: string, name: string, efforts: ('low' | 'medium')[] = ['low']) => ({
    value,
    id,
    name,
    description: '',
    efforts,
    auto: true,
  });
  const data = {
    models: [
      m('default', 'big-2', 'Default (recommended)'),
      m('big', 'big-2', 'Big 2'),
      m('small', 'small-2', 'Small 2'),
      m('claude-old', 'claude-old', 'Old', []),
    ],
    current: { model: 'big-2', effort: 'medium' as const },
  };
  const none = { model: null, effort: null };

  it("shows Claude Code's own default before anything is picked", () => {
    expect(modelView(data, null, none)).toMatchObject({ name: 'Big 2', effort: 'medium' });
  });
  it('shows the pick for the next message', () => {
    const v = modelView(data, null, { model: 'small', effort: 'low' });
    expect(v).toMatchObject({ name: 'Small 2', effort: 'low', row: { value: 'small' } });
    expect(modelView(data, null, { model: 'claude-old', effort: 'low' }).effort).toBeNull();
    // "Default" stays marked, but the name is the model behind it.
    const d = modelView(data, null, { model: 'default', effort: null });
    expect(d).toMatchObject({ name: 'Big 2', row: { value: 'default' } });
  });
  it('a live run shows what it really uses, not the pick', () => {
    const run = { model: 'small-2[1m]', effort: 'medium' as const };
    const v = modelView(data, run, { model: 'big', effort: 'low' });
    expect(v).toMatchObject({ name: 'Small 2', effort: 'medium' });
  });
  it('names a model that is not in the list by its id', () => {
    expect(modelView(data, { model: 'x-9', effort: null }, none).name).toBe('x-9');
    expect(modelView(undefined, null, none).name).toBe('Model');
  });
});
