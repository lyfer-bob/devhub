import { execFileSync } from 'node:child_process';
import { mkdtempSync, realpathSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { E2E_TOKEN } from '../playwright.config';

// Runs against the in-memory fake Notion API (DEVHUB_NOTION_FAKE=1). The fake accepts only
// this test token; nothing reaches notion.com.
const FAKE_NOTION_TOKEN = 'secret_fake_notion_token';
test.describe.configure({ mode: 'serial' });

let repo = '';
test.beforeAll(() => {
  repo = realpathSync(mkdtempSync(join(tmpdir(), 'devhub-e2e-tasks-')));
  const git = (...a: string[]) => execFileSync('git', a, { cwd: repo });
  git('init', '-q', '-b', 'main');
  writeFileSync(join(repo, 'README.md'), '# demo\n');
  git('add', '.');
  git('-c', 'user.name=e2e', '-c', 'user.email=e2e@example.com', 'commit', '-q', '-m', 'init');
});

/** The E2E keychain service outlives a run: leave no Notion token behind. */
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

test('connect Notion, map the database and see the board', async ({ page }) => {
  await disconnectNotion(page);
  await page.goto('/tasks');
  await expect(page.getByText('Notion is not connected')).toBeVisible();

  await page.goto('/connections');
  const card = page.getByTestId('conn-notion');
  await card.getByLabel('Notion token').fill(FAKE_NOTION_TOKEN);
  await card.getByRole('button', { name: 'Connect Notion' }).click();
  await expect(card).toContainText('DevHub (fake)'); // verified with users.me

  await page.goto('/tasks');
  const setup = page.getByTestId('mapping-setup');
  await setup.getByLabel('Tasks', { exact: true }).selectOption({ label: 'Tasks' });
  await setup.getByLabel('Projects', { exact: true }).selectOption({ label: 'Projects' });
  // Roles are guessed from the schema.
  await expect(setup.getByLabel('Status (board columns)')).toHaveValue('p-status');
  await expect(setup.getByLabel('Task ID (used to name the branch)')).toHaveValue('p-id');
  await setup.getByRole('button', { name: 'Save and fetch tasks' }).click();

  await expect(page.getByTestId('task-card')).toHaveCount(4);
  await expect(page.getByTestId('col-In progress')).toContainText('Refactor auth middleware');
  await expect(page.getByTestId('sync-status')).toContainText('Synced with Notion');

  // Cached: a reload shows the board straight away.
  await page.reload();
  await expect(page.getByTestId('task-card')).toHaveCount(4);
});

test('an old sync error is not shown while the next sync runs', async ({ page }) => {
  let syncing = true;
  await page.route(/\/api\/tasks\/(board|sync)/, async (route) => {
    const res = await route.fetch();
    const board = (await res.json()) as object;
    await route.fulfill({ response: res, json: { ...board, syncing, error: 'Could not reach' } });
  });
  await page.goto(`/tasks#token=${E2E_TOKEN}`);
  await expect(page.getByTestId('sync-status')).toContainText('Syncing');
  await expect(page.getByText('Could not reach')).toHaveCount(0);
  syncing = false;
  await page.reload();
  await expect(page.getByText('Could not reach')).toBeVisible();
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

test('a task in a status only the lead sets can be read, not changed', async ({ page }) => {
  await page.route(/\/tasks\/(board|sync)/, async (route) => {
    const res = await route.fetch();
    await route.fulfill({
      response: res,
      json: { ...(await res.json()), lockedOptionIds: ['st-review'] },
    });
  });
  await page.goto(`/tasks#token=${E2E_TOKEN}`);
  const card = page.getByTestId('col-Review').getByTestId('task-card').first();
  await expect(card).toHaveAttribute('draggable', 'false');
  await card.click();
  const drawer = page.getByTestId('task-drawer');
  await expect(drawer.getByTestId('task-locked')).toContainText('Only your lead');
  await expect(drawer.getByLabel('Difficulty')).toBeDisabled();
  await expect(drawer.getByRole('button', { name: 'Copy task ID' })).toBeEnabled();
  await expect(drawer.getByRole('button', { name: 'Start this task' })).toHaveCount(0);
  await expect(drawer.getByLabel('Write a comment')).toBeHidden();
});

test('drag a card to another status and edit in the drawer', async ({ page }) => {
  await page.goto(`/tasks#token=${E2E_TOKEN}`);
  const card = page.getByTestId('task-card').filter({ hasText: 'Fix login redirect loop' });
  await card.dragTo(page.getByTestId('col-Review'));
  await expect(page.getByTestId('col-Review')).toContainText('Fix login redirect loop');
  await page.reload();
  await expect(page.getByTestId('col-Review')).toContainText('Fix login redirect loop');

  await page.getByTestId('task-card').filter({ hasText: 'Add export to CSV' }).click();
  const drawer = page.getByTestId('task-drawer');
  // The Task ID row has a copy button, like Notion's. Only Chromium lets a test read the clipboard.
  await page
    .context()
    .grantPermissions(['clipboard-read', 'clipboard-write'])
    .catch(() => {});
  await drawer.getByRole('button', { name: 'Copy task ID' }).click();
  await expect(page.getByText(/^DEV-\d+ copied$/)).toBeVisible();
  if (test.info().project.name === 'chromium')
    expect(await page.evaluate(() => navigator.clipboard.readText())).toMatch(/^DEV-\d+$/);
  await drawer.getByLabel('Difficulty').selectOption({ label: '5' });
  await expect(
    page.getByTestId('task-card').filter({ hasText: 'Add export to CSV' }),
  ).toContainText('Level 5');
  // Page content is shown as text, never run.
  await expect(drawer.getByTestId('task-content')).toContainText('<script>alert(1)</script>');
  // Notion images come through the core as blob: URLs; SVG and outside images never become <img>.
  await drawer.getByTestId('task-image').first().scrollIntoViewIfNeeded();
  const shot = drawer.getByRole('img', { name: 'Evidence TC-01' });
  await expect(shot).toHaveAttribute('src', /^blob:/);
  expect(await shot.evaluate((i: HTMLImageElement) => i.complete && i.naturalWidth)).toBe(1);
  await drawer.getByTestId('task-image').nth(1).scrollIntoViewIfNeeded();
  await expect(drawer.getByTestId('task-image').nth(1)).toContainText('Could not load image');
  await expect(drawer.getByRole('link', { name: /tracker/ })).toBeVisible();
  const srcs = await page.locator('img').evaluateAll((l) => l.map((i) => i.getAttribute('src')));
  expect(srcs.every((u) => u?.startsWith('blob:') || u?.startsWith('data:'))).toBe(true);
  await shot.click();
  await expect(page.locator('.img-full img')).toBeVisible();
  await page.locator('.img-full').click();
  await expect(page.locator('.img-full')).toHaveCount(0);
  await drawer.getByLabel('Write a comment').fill('ทดสอบจาก E2E');
  await drawer.getByRole('button', { name: 'Send' }).click();
  await expect(drawer.getByTestId('task-comments')).toContainText('ทดสอบจาก E2E');
  // "Open in Notion" goes through window.open (the desktop shell hands that to the browser).
  await page.evaluate(() => {
    const w = window as unknown as { opened: string[] };
    w.opened = [];
    window.open = (u?: string | URL) => {
      w.opened.push(String(u));
      return null;
    };
  });
  await drawer.getByTestId('open-in-notion').click();
  const opened = await page.evaluate(() => (window as unknown as { opened: string[] }).opened);
  expect(opened).toHaveLength(1);
  expect(opened[0]).toMatch(/^https:\/\/www\.notion\.so\//);
  await expect(drawer).toBeVisible(); // the click did not navigate the app away
  await page.keyboard.press('Escape');
  await expect(drawer).toBeHidden();
});

test('create a task, then sort the table and see the calendar', async ({ page }) => {
  await page.goto(`/tasks#token=${E2E_TOKEN}`);
  await page.getByRole('button', { name: '+ New task' }).click();
  await page.getByLabel('New task title').fill('Write release notes');
  await page.getByLabel('New task title').press('Enter');
  await expect(page.getByTestId('col-Not started')).toContainText('Write release notes');

  await page.getByRole('radio', { name: 'Table' }).click();
  const table = page.getByTestId('task-table');
  await table.getByRole('button', { name: 'Title', exact: true }).click();
  await expect(table.locator('tbody tr').first()).toContainText('Add export to CSV');
  await page.getByLabel('Search tasks').fill('node');
  await expect(table.locator('tbody tr')).toHaveCount(1);
  await page.getByLabel('Search tasks').fill('');

  await page.getByRole('radio', { name: 'Calendar' }).click();
  await expect(page.getByTestId('task-calendar')).toContainText('December 2026');
  await expect(page.getByTestId('task-calendar')).toContainText('Refactor auth middleware');
  await page.getByRole('radio', { name: 'Board' }).click();
});

test('filter like a Notion view: ready + current sprint, toggle and remove', async ({ page }) => {
  await page.goto(`/tasks#token=${E2E_TOKEN}`);
  const bar = page.getByTestId('filter-bar');
  const cards = page.getByTestId('task-card');
  await expect(cards).toHaveCount(5);
  await expect(bar.getByTestId('filter-count')).toHaveText('Showing 5 of 5 tasks');

  await bar.getByLabel('Add filter').selectOption({ label: 'Ready to Work?' });
  await expect(bar.getByTestId('filter-chip')).toHaveText(['Ready to Work?: Checked']);
  await expect(cards).toHaveCount(3);

  await bar.getByLabel('Add filter').selectOption({ label: 'Sprint' });
  const editor = bar.getByTestId('filter-editor');
  await expect(editor.getByLabel('Property of the linked page')).toHaveValue('p-sprint-status');
  // The board shows the filter at once (draft); wait for the server copy before reloading.
  const saved = page.waitForResponse(
    async (r) =>
      r.url().endsWith('/api/tasks/filter') &&
      r.request().method() === 'PUT' &&
      (r.request().postData() ?? '').includes('sp-current'),
  );
  await editor.getByLabel('Current').check();
  expect((await saved).ok()).toBe(true);
  await expect(bar.getByTestId('filter-chip').nth(1)).toHaveText('Sprint: Current');
  await expect(cards).toHaveCount(2);
  await expect(page.getByTestId('task-board')).not.toContainText('Fix login redirect loop');
  // Empty columns are hidden while filtering.
  await expect(page.getByTestId('col-Done')).toHaveCount(0);

  // Saved on the server: still there after a reload.
  await page.reload();
  await expect(cards).toHaveCount(2);
  await expect(bar.getByTestId('filter-count')).toHaveText('Showing 2 of 5 tasks');

  await bar.getByTestId('filter-toggle').click();
  await expect(cards).toHaveCount(5);
  await bar.getByTestId('filter-toggle').click();
  await expect(cards).toHaveCount(2);

  for (let i = 0; i < 2; i++) {
    await bar.getByTestId('filter-chip').first().click();
    const saved = page.waitForResponse(
      (r) => r.url().endsWith('/api/tasks/filter') && r.request().method() === 'PUT',
    );
    await bar.getByRole('button', { name: 'Remove this filter' }).click();
    expect((await saved).ok()).toBe(true);
  }
  await expect(bar.getByTestId('filter-chip')).toHaveCount(0);
  await expect(cards).toHaveCount(5);
  // Saved on the server, not just in the page's draft.
  await page.reload();
  await expect(cards).toHaveCount(5);
  await expect(bar.getByTestId('filter-chip')).toHaveCount(0);
});

test('start a task: branch, In progress, and a Claude session with the task', async ({ page }) => {
  await page.goto(`/claude#token=${E2E_TOKEN}`);
  await page.getByRole('button', { name: '+ Add' }).click();
  await page.getByLabel('Project folder path').fill(repo);
  await page.getByLabel('Project folder path').press('Enter');
  await expect(page.getByRole('button', { name: '+ New session' })).toBeVisible();

  await page.goto('/tasks');
  await page.getByTestId('task-card').filter({ hasText: 'Write release notes' }).click();
  await page.getByTestId('task-drawer').getByRole('button', { name: 'Start this task' }).click();
  await expect(page.getByTestId('page-claude')).toBeVisible();
  await expect(page.getByTestId('messages')).toContainText(
    'Start working on this task from Notion',
  );
  await expect(page.getByTestId('messages')).toContainText('Write release notes');

  const branch = execFileSync('git', ['branch', '--show-current'], { cwd: repo, encoding: 'utf8' });
  expect(branch.trim()).toMatch(/^feature\/DEV-\d+-write-release-notes$/);

  await page.goto('/tasks');
  await expect(page.getByTestId('col-In progress')).toContainText('Write release notes');
});

test('cross-links and Cmd+K find the started task, its branch and session', async ({ page }) => {
  await page.goto(`/tasks#token=${E2E_TOKEN}`);
  await page.getByTestId('task-card').filter({ hasText: 'Write release notes' }).click();
  const related = page.getByTestId('task-related');
  await expect(related).toContainText(/feature\/DEV-\d+-write-release-notes/);
  await related.getByRole('button', { name: /Claude session/ }).click();
  await expect(page.getByTestId('page-claude')).toBeVisible();
  // The session links back to its task.
  const chip = page.getByTestId('xlink-task');
  await expect(chip).toContainText('Write release notes', { timeout: 10_000 });
  await chip.click();
  await expect(page.getByTestId('task-drawer')).toContainText('Write release notes');
  await page.keyboard.press('Escape');

  // Cmd+K searches tasks, sessions and repos, not just pages.
  await page.keyboard.press(`${process.platform === 'darwin' ? 'Meta' : 'Control'}+k`);
  await page.locator('[cmdk-input]').fill('release notes');
  const group = (name: string) =>
    page
      .locator('[cmdk-group]')
      .filter({ has: page.locator('[cmdk-group-heading]', { hasText: new RegExp(`^${name}$`) }) });
  await expect(group('Task').locator('[cmdk-item]').first()).toContainText('Write release notes');
  // The session started for the task is found too.
  await expect(group('Claude session')).toContainText('Write release notes');
  await page.goto('/');
  // A key pressed before the app runs is lost.
  await expect(page.getByTestId('page-home')).toBeVisible();
  await page.keyboard.press(`${process.platform === 'darwin' ? 'Meta' : 'Control'}+k`);
  await page.locator('[cmdk-input]').fill('release notes');
  await group('Task').locator('[cmdk-item]', { hasText: 'Write release notes' }).click();
  await expect(page.getByTestId('page-tasks')).toBeVisible();
  await expect(page.getByTestId('task-drawer')).toContainText('Write release notes');
});

test('a Notion link in a Claude answer opens the task in DevHub', async ({ page }) => {
  const board = await page.request.get('/api/tasks/board', {
    headers: { 'x-devhub-token': E2E_TOKEN },
  });
  const { tasks } = (await board.json()) as { tasks: { id: string; title: string }[] };
  const task = tasks.find((x) => x.title === 'Write release notes')!;

  await page.goto(`/claude#token=${E2E_TOKEN}`);
  await page
    .locator('.proj')
    .filter({ hasText: basename(repo) })
    .click();
  await page.getByRole('button', { name: '+ New session' }).click();
  const box = page.getByLabel('Message to Claude');
  await box.fill(`https://www.notion.so/acme/Notes-${task.id.replace(/-/g, '')}`);
  await box.press('Enter');
  await page.getByTestId('messages').locator('.msg-text a').click();
  await expect(page.getByTestId('page-tasks')).toBeVisible();
  await expect(page.getByTestId('task-drawer')).toContainText('Write release notes');
});
