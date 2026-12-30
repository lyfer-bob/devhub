// Runs after tasks.spec.ts (alphabetical): it maps the Leave / OT databases too, and the
// Tasks mapping outlives the run.
import { expect, test, type Page } from '@playwright/test';
import { E2E_TOKEN, sprintSinceLastWeek } from '../playwright.config';

// Fake Notion (DEVHUB_NOTION_FAKE=1) seeds sick leave on the weekday before today and 2 h OT
// (booked to DEV-143) on the weekday before that. The server
// does not know which person is the user, so only days with commits or changed texts have tasks.
const FAKE_NOTION_TOKEN = 'secret_fake_notion_token';
const IDS = {
  tasksDs: '11111111-1111-4111-8111-111111111111',
  projectsDs: '22222222-2222-4222-8222-222222222222',
  leaveDs: '33333333-3333-4333-8333-333333333333',
  otDs: '44444444-4444-4444-8444-444444444444',
};
test.describe.configure({ mode: 'serial' });

const ymd = (d: Date) =>
  `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
function prevWeekday(d: Date) {
  const x = new Date(d.getFullYear(), d.getMonth(), d.getDate() - 1);
  while (x.getDay() === 0 || x.getDay() === 6) x.setDate(x.getDate() - 1);
  return x;
}
const today = new Date();
const sick = prevWeekday(today);

const headers = { 'x-devhub-token': E2E_TOKEN, 'content-type': 'application/json' };

async function disconnectNotion(page: Page) {
  await page.goto(`/connections#token=${E2E_TOKEN}`);
  const card = page.getByTestId('conn-notion');
  await expect(card).toHaveAttribute('data-state', /on|off/);
  if ((await card.getAttribute('data-state')) === 'on') {
    await card.getByRole('button', { name: 'Disconnect' }).click();
    await expect(card).toHaveAttribute('data-state', 'off');
  }
}

test.afterAll(async ({ browser }) => {
  const page = await browser.newPage();
  await disconnectNotion(page);
  await page.close();
});

test('connect Notion with leave + OT databases', async ({ page }) => {
  await disconnectNotion(page);
  const card = page.getByTestId('conn-notion');
  await card.getByLabel('Notion token').fill(FAKE_NOTION_TOKEN);
  await card.getByRole('button', { name: 'Connect Notion' }).click();
  await expect(card).toHaveAttribute('data-state', 'on');

  const put = await page.request.put('/api/tasks/mapping', {
    headers,
    data: {
      tasks: {
        dataSourceId: IDS.tasksDs,
        title: 'title',
        status: 'p-status',
        assignee: 'p-assignee',
        due: 'p-due',
        project: 'p-project',
        difficulty: 'p-diff',
        taskId: 'p-id',
      },
      projects: IDS.projectsDs,
      leave: IDS.leaveDs,
      ot: IDS.otDs,
    },
  });
  expect(put.ok()).toBe(true);
  const sync = await page.request.post('/api/tasks/sync', { headers, data: { full: true } });
  expect(sync.ok()).toBe(true);
});

test('dashboard overview and the Timesheet menu', async ({ page }) => {
  await page.goto(`/dashboard#token=${E2E_TOKEN}`);
  await expect(page.getByTestId('dash-overview')).toBeVisible();
  await expect(page.getByTestId('ov-sprint')).toContainText('Refactor auth middleware');
  await expect(page.getByTestId('ov-due')).toContainText('Refactor auth middleware');
  await expect(page.getByTestId('ov-month')).toContainText(' h');
  await expect(page.getByTestId('ov-leave')).toContainText('Sick leave');
  await expect(page.getByTestId('ov-commits').locator('.spark > div')).toHaveCount(14);

  // Timesheet is its own page, right under Calendar in the sidebar.
  const nav = page.getByRole('navigation', { name: 'Main' }).getByRole('link');
  const names = await nav.allTextContents();
  expect(names.findIndex((n) => n.includes('Timesheet'))).toBe(
    names.findIndex((n) => n.includes('Calendar')) + 1,
  );
  await nav.filter({ hasText: 'Timesheet' }).click();
  await expect(page).toHaveURL(/\/timesheet/);
  await expect(page.getByTestId('ts-heatmap')).toBeVisible();
});

test('points of the sprint with the reasons', async ({ page }) => {
  const config = await (await page.request.get('/api/dashboard/config', { headers })).json();
  expect(
    (
      await page.request.put('/api/dashboard/config', {
        headers,
        data: { ...config, ...sprintSinceLastWeek() },
      })
    ).ok(),
  ).toBe(true);
  await page.goto(`/dashboard#token=${E2E_TOKEN}`);
  await page.getByRole('radio', { name: 'Sprint points' }).click();
  await expect(page.getByTestId('sprint-title')).toContainText('Sprint');
  const table = page.getByTestId('pts-table');
  await expect(table).toBeVisible();
  await table.locator('tbody tr').first().click();
  // On a weekend the day's work is the overtime alone: one task.
  await expect(page.getByTestId('pts-why')).toContainText(
    /of the day's|the only task with work that day/,
  );
  // The hours follow the points: 2 points = 8 h.
  const cells = await table.locator('tbody tr').first().locator('td').allTextContents();
  expect(Number(cells[1])).toBe(parseFloat(cells[4]!) * 4);
  await expect(page.getByTestId('pts-capacity')).toContainText(/\d+ days × 2/);
  // Points only for the days up to today.
  await expect(page.getByTestId('pts-total')).toContainText(/Up to today: \d+ man-days? × 2/);
  await expect(page.getByTestId('pts-total')).toContainText('/');
  await expect(page.getByTestId('pts-chart').locator('rect:not([data-cap])')).toHaveCount(5);
  // Summary for the lead, one line per task, and a Copy button.
  const summary = page.getByTestId('pts-summary');
  await expect(summary.locator('pre')).toContainText(/^Sprint \d+ \(total [\d.]+ points\)/);
  await expect(summary.locator('pre')).toContainText(/DEV-\d+ {2}[\d.]+ {2}points/);
  await page
    .context()
    .grantPermissions(['clipboard-read', 'clipboard-write'])
    .catch(() => {});
  await summary.getByRole('button', { name: 'Copy' }).click();
  await expect(page.getByText('Points summary copied')).toBeVisible();

  await page.getByRole('button', { name: 'Previous sprint' }).click();
  await expect(page.getByTestId('sprint-title')).not.toHaveText('');
});

test('monthly timesheet: leave, override and export', async ({ page }) => {
  await page.goto(`/timesheet#token=${E2E_TOKEN}`);
  await expect(page.getByTestId('page-timesheet')).toBeVisible();
  await expect(page.getByTestId('ts-heatmap')).toBeVisible();
  if (sick.getMonth() !== today.getMonth())
    await page.getByRole('button', { name: 'Previous month' }).click();

  const sickCell = page.locator(`[data-date="${ymd(sick)}"]`);
  await expect(sickCell).toHaveAttribute('data-kind', 'leave');
  await expect(sickCell).toContainText('Sick leave');
  await sickCell.click();
  await expect(page.getByTestId('ts-day')).toContainText('Sick leave');
  await expect(page.getByTestId('ts-leave')).toContainText('Sick leave 1');

  // Manual override on the sick day: 8 h on one task, then back to automatic.
  const day = page.getByTestId('ts-day');
  await day.getByRole('button', { name: 'Edit' }).click();
  await day.getByRole('button', { name: '+ Add task' }).click();
  // Type to find the task; Enter picks the first match, which then shows as a button.
  const pick = day.getByRole('combobox', { name: 'Task' });
  await pick.fill('no such task');
  await expect(day).toContainText('No task found');
  await pick.fill('');
  await expect(day.getByRole('option').first()).toBeVisible();
  await pick.press('Enter');
  await expect(day.getByRole('button', { name: /^Task: / })).toBeVisible();
  await day.getByLabel('Hours').fill('8');
  await day.getByRole('button', { name: 'Save' }).click();
  await expect(sickCell).toHaveAttribute('data-kind', 'work');
  await expect(sickCell).toContainText('8 h');
  await expect(day).toContainText('edited by you');
  await day.getByRole('button', { name: 'Edit' }).click();
  await day.getByRole('button', { name: 'Use automatic hours' }).click();
  await expect(sickCell).toHaveAttribute('data-kind', 'leave');

  const dl = page.waitForEvent('download');
  await page.getByRole('button', { name: 'Export Excel' }).click();
  const file = await dl;
  expect(file.suggestedFilename()).toMatch(/^timesheet_\d{4}-\d{2}\.xlsx$/);
});

test('home shows man-hours and points', async ({ page }) => {
  await page.goto(`/#token=${E2E_TOKEN}`);
  await expect(page.getByTestId('home-manhour')).not.toHaveText(/^–/);
  await expect(page.getByTestId('home-points')).not.toHaveText(/^–/);
});
