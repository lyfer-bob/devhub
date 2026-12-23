import { describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { EnvReport } from '@devhub/shared';
import { EnvFileCard } from './EnvFileCard';

const report: EnvReport = {
  path: '/Users/x/Library/Application Support/DevHub/.env',
  found: true,
  applied: ['DEVHUB_DAY_POINTS'],
  problems: [
    { key: 'NOTION_TOKEN', reason: 'is a secret: not read from .env' },
    { key: '<img src=x onerror=alert(1)>', reason: 'unknown key' },
  ],
  keys: [{ key: 'DEVHUB_DAY_POINTS', about: 'points per day' }],
};
vi.mock('../../lib/api', () => ({
  api: { envFile: vi.fn(async () => report), reloadEnvFile: vi.fn(async () => report) },
}));

describe('EnvFileCard', () => {
  it('lists used and refused keys as plain text', async () => {
    const el = document.createElement('div');
    document.body.append(el);
    const qc = new QueryClient();
    await act(async () => {
      createRoot(el).render(
        <QueryClientProvider client={qc}>
          <EnvFileCard />
        </QueryClientProvider>,
      );
    });
    await act(async () => {
      await new Promise((r) => setTimeout(r, 0));
    });
    expect(el.querySelector('[data-testid="env-applied"]')?.textContent).toContain(
      'DEVHUB_DAY_POINTS',
    );
    const problems = el.querySelector('[data-testid="env-problems"]');
    expect(problems?.textContent).toContain('NOTION_TOKEN');
    expect(problems?.querySelector('img')).toBeNull();
    expect(problems?.textContent).toContain('<img src=x onerror=alert(1)>');
  });
});
