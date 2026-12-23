// The person filter on a board of 10,000 tasks and 40 people, on the production build, in the
// app's engine (WebKit) and Chromium: picking a person is quick and never freezes the page.
// Opt-in with the other budgets: `pnpm perf`.
import { expect, test, type Page } from '@playwright/test';
import { E2E_TOKEN } from '../playwright.config';

test.skip(!process.env.DEVHUB_PERF, 'perf budget runs with `pnpm perf`');
test.describe.configure({ mode: 'serial', timeout: 120_000 });

const SLOW = process.env.CI ? 2.5 : 1; // CI machines are slower
/** From the click to the new page, painted. */
const PICK_MS = 200 * SLOW;
/** The longest the page may stand still (no frame) while switching. */
const BLOCK_MS = 100 * SLOW;

const TASKS = '11111111-1111-4111-8111-111111111111';
const FAKES = 'http://127.0.0.1:6517'; // the perf server's port + 2000
const headers = { 'x-devhub-token': E2E_TOKEN, 'content-type': 'application/json' };
const people = Array.from(
  { length: 40 },
  (_, i) => `aaaaaaaa-0000-4000-8000-0000000000${String(i + 1).padStart(2, '0')}`,
);

test('a board of 10,000 tasks to work on', async ({ page }) => {
  const have = await page.request.get('/api/tasks/board', { headers });
  if (((await have.json()) as { tasks?: unknown[] }).tasks?.length) return; // the other browser made it
  const put = await page.request.put('/api/connections/notion/token', {
    headers,
    data: { token: 'secret_fake_notion_token' },
  });
  expect(put.ok(), await put.text()).toBe(true);
  await page.request.post(`${FAKES}/_control/notion/many`, {
    data: { ds: TASKS, n: 10_000, people },
  });
  const map = await page.request.put('/api/tasks/mapping', {
    headers,
    data: {
      tasks: {
        dataSourceId: TASKS,
        title: 'title',
        status: 'p-status',
        assignee: 'p-assignee',
        due: 'p-due',
        project: 'p-project',
        difficulty: 'p-diff',
        taskId: 'p-id',
      },
      projects: null,
      leave: null,
      ot: null,
    },
  });
  expect(map.ok(), await map.text()).toBe(true);
  await page.request.post('/api/tasks/sync', { headers, data: {}, timeout: 90_000 });
});

/** Clicks the person with this name; the time to `done` and the longest gap between frames. */
async function pick(page: Page, index: number, done: string) {
  await page.getByTestId('person-picker').click();
  await expect(page.getByTestId('person-menu')).toBeVisible();
  return page.evaluate(
    ({ index, done }) =>
      new Promise<{ ms: number; gap: number }>((res) => {
        const row = document.querySelectorAll<HTMLElement>('.person-row')[index]!;
        const name = row.querySelector('.person-name')!.textContent;
        const t0 = performance.now();
        let last = t0;
        let gap = 0;
        const frame = () => {
          const now = performance.now();
          gap = Math.max(gap, now - last);
          last = now;
          const shown = document.querySelector('[data-testid=person-picker] .person-name');
          if (shown?.textContent === name && document.querySelector(done))
            res({ ms: now - t0, gap });
          else requestAnimationFrame(frame);
        };
        row.click();
        requestAnimationFrame(frame);
      }),
    { index, done },
  );
}

test('picking a person never freezes Tasks or the Dashboard', async ({ page }) => {
  await page.goto(`/tasks#token=${E2E_TOKEN}`);
  await expect(page.getByTestId('filter-count')).toContainText('of 10,004', { timeout: 60_000 });
  const report: string[] = [];
  const check = async (where: string, done: string) => {
    const runs: { ms: number; gap: number }[] = [];
    // Everyone (all 10,000) → a person → another → everyone again …
    for (const i of [0, 2, 5, 0, 8, 1]) runs.push(await pick(page, i, done));
    const ms = Math.max(...runs.map((r) => r.ms));
    const gap = Math.max(...runs.map((r) => r.gap));
    report.push(`${where}: slowest ${ms.toFixed(0)}, longest pause ${gap.toFixed(0)}`);
    expect(ms, `${where}: pick`).toBeLessThan(PICK_MS);
    expect(gap, `${where}: pause`).toBeLessThan(BLOCK_MS);
  };
  await check('Tasks board', '[data-testid=task-card]');
  await page.getByRole('radio', { name: 'Table' }).click();
  await check('Tasks table', '[data-testid=page-tasks] table tbody tr');
  await page.getByRole('radio', { name: 'Board' }).click();
  await page.getByTestId('nav-dashboard').click();
  await expect(page.getByTestId('dash-overview')).toBeVisible();
  await check('Overview', '.ov[aria-busy=false]');
  await page.getByRole('radio', { name: 'Sprint points' }).click();
  await expect(page.getByTestId('pts-total')).toBeVisible();
  await check('Sprint points', '.pts[aria-busy=false]');
  await page.request.patch('/api/settings', { headers, data: { personFilter: { pages: {} } } });
  console.log(`person filter, 10,000 tasks (ms): ${report.join(' · ')}`);
});
