import { afterEach, expect, it } from 'vitest';
import { setLang } from '@devhub/shared';
import { nextDaily, nextSummary } from './ReportCards';

const s = { on: true, time: '17:00', next: { sprint: 24, date: '2026-12-11' }, problem: null };
afterEach(() => setLang('en'));

it('says when the next summary goes out', () => {
  expect(nextSummary(s)).toBe('Next: Sprint 24, Friday 11 December at 17:00');
  expect(nextSummary({ ...s, on: false })).toBe('Off · would go out on Friday 11 December');
  expect(nextSummary({ ...s, next: null })).toContain('No working day left');
  expect(nextSummary({ ...s, problem: 'Who are you?' })).toBe('Who are you?');
  setLang('th');
  expect(nextSummary(s)).toMatch(/^ครั้งถัดไป: Sprint 24 .*11 ธันวาคม.* เวลา 17:00$/);
});

it('says when the next daily report goes out', () => {
  const d = {
    on: true,
    time: '17:00',
    from: '08:30',
    to: '17:00',
    lang: 'th' as const,
    next: '2026-12-04',
    problem: null,
  };
  expect(nextDaily(d)).toBe('Next: Friday 4 December at 17:00');
  expect(nextDaily({ ...d, on: false })).toBe('Off · would go out on Friday 4 December');
  expect(nextDaily({ ...d, next: null })).toContain('No working day left');
  expect(nextDaily({ ...d, problem: 'Who are you?' })).toBe('Who are you?');
});
