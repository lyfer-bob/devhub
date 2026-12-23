import { describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import type { Approval, Question } from '@devhub/shared';
import { QuestionCard, answerText, startIndex } from './QuestionCard';
import { budget } from '../../lib/budget';

vi.mock('../../lib/api', () => ({ api: { claude: { answer: vi.fn(), decide: vi.fn() } } }));

const opt = (label: string, recommended = false, description = '') => ({
  label,
  value: recommended ? `${label} (Recommended)` : label,
  description,
  recommended,
});

describe('QuestionCard', () => {
  it('starts on Claude’s pick and joins several picks', () => {
    const q: Question = {
      question: 'q?',
      header: '',
      multiSelect: false,
      options: [opt('a'), opt('b', true)],
    };
    expect(startIndex(q)).toBe(1);
    expect(startIndex({ ...q, options: [opt('a'), opt('b')] })).toBe(0);
    expect(answerText({ values: ['a', 'b'], own: null })).toBe('a, b');
    expect(answerText({ values: ['a'], own: '  mine ' })).toBe('mine');
    expect(answerText(undefined)).toBe('');
  });

  it('shows Claude’s text as text, never as HTML', () => {
    const evil = '<img src=x onerror="window.__pwned=1"><script>window.__pwned=1</script>';
    const approval: Approval = {
      id: 'a1',
      tool: 'AskUserQuestion',
      title: 'Claude มีคำถาม',
      input: {},
      diff: null,
      kind: 'question',
      questions: [
        {
          question: evil,
          header: evil,
          multiSelect: false,
          options: [{ ...opt(evil, true, evil), preview: evil }, opt('b')],
        },
      ],
    };
    const host = document.createElement('div');
    document.body.append(host);
    act(() => createRoot(host).render(<QuestionCard runId="r1" approval={approval} />));
    expect(host.querySelector('img, script')).toBeNull();
    expect(host.textContent).toContain('<script>');
    expect((window as unknown as { __pwned?: number }).__pwned).toBeUndefined();
  });

  it('renders the largest question Claude can send quickly', () => {
    const long = 'ข'.repeat(2000);
    const questions: Question[] = Array.from({ length: 4 }, (_, i) => ({
      question: `${i} ${long}`,
      header: 'h'.repeat(40),
      multiSelect: i % 2 === 1,
      options: Array.from({ length: 6 }, (_, j) => ({
        ...opt(`o${j} ${long}`, j === 0, long),
        preview: long,
      })),
    }));
    const approval: Approval = {
      id: 'a2',
      tool: 'AskUserQuestion',
      title: 't',
      input: {},
      diff: null,
      kind: 'question',
      questions,
    };
    const host = document.createElement('div');
    document.body.append(host);
    const t0 = performance.now();
    act(() => createRoot(host).render(<QuestionCard runId="r1" approval={approval} />));
    const ms = performance.now() - t0;
    expect(host.querySelectorAll('[data-testid="q-opt"]')).toHaveLength(24);
    // jsdom is far slower than a browser; a real frame is 16 ms.
    expect(ms).toBeLessThan(budget(200));
  });
});
