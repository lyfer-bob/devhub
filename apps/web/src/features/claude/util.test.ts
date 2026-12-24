import { describe, expect, it } from 'vitest';
import { fmtElapsed, questionSummary, modelView, sumUsage } from './util';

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
