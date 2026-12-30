import { execFileSync } from 'node:child_process';
import { mkdtempSync, realpathSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { E2E_TOKEN, fakesUrl } from '../playwright.config';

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

const TASK_WITH_PICTURES = ['Add export to CSV', 'Fix login redirect loop'] as const;

/** Phone screens side by side with a caption above each, two rows: before and after. */
const phones = `<body style="margin:0;background:#fff;font:24px sans-serif;display:grid;gap:12px;
  grid-template-columns:repeat(4,1fr)">${'<div>all codes known<div style="height:900px;background:linear-gradient(#ddd6f0,#eee)"></div>After</div>'.repeat(8)}</body>`;
const lines = `<body style="margin:0;background:#fff;font:20px sans-serif">${'<p>a line of a log</p>'.repeat(400)}</body>`;

/** Every way a capture comes out: [name, width, height, type]. */
const CAPTURES = [
  ['before-after.png', 1600, 1900, 'png', phones],
  ['long-page.png', 700, 5000, 'png', lines],
  ['wide-table.png', 5000, 500, 'png', lines],
  ['photo.jpg', 2400, 1600, 'jpeg', phones],
  ['one-window.png', 1360, 860, 'png', phones],
  ['button.png', 40, 30, 'png', lines],
] as const;

async function openPicture(page: Page, task: string, name: string) {
  const card = page.getByTestId('task-card').filter({ hasText: task });
  if (!(await page.getByTestId('task-drawer').isVisible())) await card.click();
  const small = page.getByTestId('task-drawer').getByRole('img', { name });
  await page
    .getByTestId('task-image')
    .filter({ has: page.locator('figcaption', { hasText: name }) })
    .scrollIntoViewIfNeeded();
  await expect(small).toHaveAttribute('src', /^blob:/);
  await small.click();
  const picture = page.getByTestId('image-view').getByRole('img');
  await expect(picture).toBeVisible();
  return picture;
}

/** The four corners are on screen and nothing lies over them. */
async function cornersSeen(picture: Locator) {
  return picture.evaluate((i) => {
    const r = i.getBoundingClientRect();
    const at = (x: number, y: number) => document.elementFromPoint(x, y) === i;
    // 6 px in: the corners are round.
    return [
      at(r.left + 6, r.top + 6),
      at(r.right - 6, r.top + 6),
      at(r.left + 6, r.bottom - 6),
      at(r.right - 6, r.bottom - 6),
    ];
  });
}

test('captures of every shape are put in Notion', async ({ page, browser }, info) => {
  // The capture: a real screenshot of a page, taken by the browser.
  const camera = await browser.newPage({ deviceScaleFactor: 1 });
  for (const [i, [name, width, height, type, html]] of CAPTURES.entries()) {
    await camera.setViewportSize({ width, height });
    await camera.setContent(html);
    const shot = await camera.screenshot({ type });
    // In Notion: pictures on two different tasks.
    const res = await page.request.post(`${fakesUrl(info.project.name)}/_control/notion/picture`, {
      data: {
        title: TASK_WITH_PICTURES[i % 2],
        name,
        type: `image/${type}`,
        base64: shot.toString('base64'),
      },
    });
    expect(res.ok()).toBe(true);
  }
  await camera.close();
});

// One test for each window: every picture opens a fresh page, which is slow on a CI machine.
for (const win of [
  { width: 1360, height: 860 },
  { width: 900, height: 600 },
  { width: 1920, height: 1080 },
]) {
  test(`a capture opens whole from its task in ${win.width}×${win.height}`, async ({ page }) => {
    test.slow();
    await page.setViewportSize(win);
    for (const [i, [name, w, h]] of CAPTURES.entries()) {
      await page.goto('about:blank');
      await page.goto(`/tasks#token=${E2E_TOKEN}`);
      const picture = await openPicture(page, TASK_WITH_PICTURES[i % 2]!, name);
      const what = `${name} in ${win.width}×${win.height}`;
      // It is the capture itself, not cut or scaled on the way.
      expect(
        await picture.evaluate((p: HTMLImageElement) => [p.naturalWidth, p.naturalHeight]),
        what,
      ).toEqual([w, h]);
      const b = (await picture.boundingBox())!;
      expect(b.x, what).toBeGreaterThanOrEqual(0);
      expect(b.y, what).toBeGreaterThanOrEqual(0);
      expect(b.x + b.width, what).toBeLessThanOrEqual(win.width);
      expect(b.y + b.height, what).toBeLessThanOrEqual(win.height);
      expect(Math.abs(b.x + b.width / 2 - win.width / 2), what).toBeLessThan(2);
      // The space above is the bar's (56) and below 24: no empty half of a window.
      expect(Math.abs(b.y - 56 - (win.height - 24 - b.y - b.height)), what).toBeLessThan(2);
      expect(Math.abs(b.width / b.height / (w / h) - 1), what).toBeLessThan(0.05);
      // As large as fits, and never blown up.
      const fit = Math.min(1, (win.width - 48) / w, (win.height - 80) / h);
      expect(Math.abs(b.width - w * fit), what).toBeLessThan(2);
      expect(await cornersSeen(picture), what).toEqual([true, true, true, true]);

      // Esc closes the picture, not the task.
      await page.keyboard.press('Escape');
      await expect(page.getByTestId('image-view')).toHaveCount(0);
      await expect(page.getByTestId('task-drawer')).toBeVisible();
    }
  });
}

test('an open picture: enlarge, scroll to every edge, drag, resize the window', async ({
  page,
}) => {
  const win = { width: 1360, height: 860 };
  await page.setViewportSize(win);
  await page.goto(`/tasks#token=${E2E_TOKEN}`);
  const view = page.getByTestId('image-view');
  const picture = await openPicture(page, TASK_WITH_PICTURES[0], 'before-after.png');
  const at = async () => (await picture.boundingBox())!;
  const whole = await at();
  // The task behind it is dimmed too.
  const z = await page.evaluate(() =>
    ['.img-overlay', '.drawer'].map((q) => +getComputedStyle(document.querySelector(q)!).zIndex),
  );
  expect(z[0]).toBeGreaterThan(z[1]!);

  // A click enlarges to the picture's own size, and the spot clicked on stays under the pointer.
  const spot = { x: whole.x + whole.width * 0.4, y: whole.y + whole.height * 0.75 };
  await page.mouse.click(spot.x, spot.y);
  await expect(view.getByText('100%')).toBeVisible();
  let b = await at();
  expect(Math.round(b.width)).toBe(1600);
  expect(Math.abs((spot.x - b.x) / b.width - 0.4)).toBeLessThan(0.01);
  expect(Math.abs((spot.y - b.y) / b.height - 0.75)).toBeLessThan(0.01);

  // The wheel reaches the bottom right corner and the top left one.
  // WebKit can drop a wheel event sent right after the picture grew; a real wheel sends many.
  await expect(async () => {
    await page.mouse.wheel(4000, 4000);
    await page.waitForTimeout(200);
    const p = await at();
    expect(p.y + p.height).toBeLessThan(win.height);
    expect(p.x + p.width).toBeLessThan(win.width);
  }).toPass({ timeout: 5000 });
  await expect(async () => {
    await page.mouse.wheel(-4000, -4000);
    await page.waitForTimeout(200);
    const p = await at();
    expect(p.y).toBeGreaterThanOrEqual(0);
    expect(p.x).toBeGreaterThanOrEqual(0);
  }).toPass({ timeout: 5000 });

  // Dragging moves it and does not count as a click.
  b = await at();
  await page.mouse.move(600, 500);
  await page.mouse.down();
  await page.mouse.move(400, 350, { steps: 4 });
  await page.mouse.up();
  await expect.poll(async () => Math.round((await at()).y - b.y)).toBe(-150);
  await expect(view.getByText('100%')).toBeVisible();

  // Buttons and keys; a click on the enlarged picture shows all of it again.
  await view.getByRole('button', { name: 'Larger' }).click();
  await expect(view.getByText('150%')).toBeVisible();
  await page.keyboard.press('-');
  await expect(view.getByText('100%')).toBeVisible();
  await page.mouse.click(600, 500);
  await expect.poll(async () => Math.round((await at()).width)).toBe(Math.round(whole.width));
  await expect(view.getByRole('button', { name: 'Smaller' })).toBeDisabled();

  // The window changes size: still whole.
  await page.setViewportSize({ width: 1000, height: 640 });
  await expect.poll(async () => Math.round((await at()).height)).toBe(640 - 80);
  expect(await cornersSeen(picture)).toEqual([true, true, true, true]);
  await page.setViewportSize(win);
  await expect.poll(async () => Math.round((await at()).height)).toBe(win.height - 80);

  // Beside the picture closes the viewer only.
  await page.mouse.click(5, win.height / 2);
  await expect(view).toHaveCount(0);
  await expect(page.getByTestId('task-drawer')).toBeVisible();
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
  await page.getByTestId('image-view').getByRole('button', { name: 'Close' }).click();
  await expect(page.locator('.img-full')).toHaveCount(0);
  // Pictures above load when they come near and push the form down: click once they are all there.
  await expect(async () => {
    await drawer.getByLabel('Write a comment').scrollIntoViewIfNeeded();
    await expect(drawer.getByText('Loading image…')).toHaveCount(0, { timeout: 500 });
  }).toPass({ timeout: 10_000 });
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
  const messages = page.getByTestId('messages');
  await expect(messages).toContainText(/Do DEV-\d+: Write release notes/);
  // The page is a file to open, not a wall of text in the message.
  await expect(messages).not.toContainText('Acceptance Criteria');
  await messages.getByRole('button', { name: /^DEV-\d+\.md$/ }).click();
  await expect(page.getByRole('dialog')).toContainText('Acceptance Criteria');
  await page.keyboard.press('Escape');
  // Claude is asked for proof, not only for the change.
  await expect(page.getByTestId('messages')).toContainText('prove that it works');
  await expect(page.getByTestId('messages')).toContainText('what is not tested yet');

  const branch = execFileSync('git', ['branch', '--show-current'], { cwd: repo, encoding: 'utf8' });
  expect(branch.trim()).toMatch(/^feature\/DEV-\d+-write-release-notes$/);

  await page.goto('/tasks');
  await expect(page.getByTestId('col-In progress')).toContainText('Write release notes');
});

test('a started task goes on in its session, and finished ones fold away', async ({ page }) => {
  await page.goto(`/tasks#token=${E2E_TOKEN}`);
  const card = page.getByTestId('task-card').filter({ hasText: 'Write release notes' });
  const drawer = page.getByTestId('task-drawer');
  await card.click();
  await expect(drawer.getByRole('button', { name: 'Start this task' })).toHaveCount(0);
  await drawer.getByRole('button', { name: 'Continue this task' }).click();
  // The same session, with its first message; no second one was made.
  await expect(page.getByTestId('messages')).toContainText(/Do DEV-\d+: Write release notes/);
  const side = page.getByRole('list', { name: /^Sessions of/ });
  const row = side.getByRole('listitem').filter({ hasText: /DEV-\d+ Write release notes/ });
  await expect(row).toHaveCount(1);
  await expect(page.locator('.claude-plan')).toContainText('Write release notes');

  // Once the task is done its session is folded, but still there.
  const headers = { 'x-devhub-token': E2E_TOKEN };
  const board = await (await page.request.get('/api/tasks/board', { headers })).json();
  const task = board.tasks.find((x: { title: string }) => x.title === 'Write release notes');
  const setStatus = async (id: string, name: string) => {
    const option = { id, name, color: 'green' };
    const res = await page.request.patch(`/api/tasks/pages/${task.id}`, {
      headers,
      data: { propId: 'p-status', value: { type: 'status', option } },
    });
    expect(res.ok()).toBe(true);
  };
  const before = task.props['p-status'].option;
  await setStatus('st-done', 'Done');
  await page.getByRole('button', { name: '+ New session' }).click();
  const fold = side.getByRole('button', { name: 'Finished tasks (1)' });
  await expect(fold).toHaveAttribute('aria-expanded', 'false');
  await expect(row).toHaveCount(0);
  await fold.click();
  await row.getByRole('button').first().click();
  await expect(page.getByTestId('messages')).toContainText('Write release notes');
  await setStatus(before.id, before.name);

  // A fresh session is still one click further.
  await page.goto('/tasks');
  await card.click();
  await drawer.getByRole('button', { name: 'Start over in a new session' }).click();
  await expect(drawer.getByRole('button', { name: 'Start this task' })).toBeEnabled();
});

test('cross-links and Cmd+K find the started task, its branch and session', async ({ page }) => {
  await page.goto(`/tasks#token=${E2E_TOKEN}`);
  await page.getByTestId('task-card').filter({ hasText: 'Write release notes' }).click();
  const related = page.getByTestId('task-related');
  await expect(related).toContainText(/feature\/DEV-\d+-write-release-notes/);
  await related.getByRole('button', { name: /Claude session/ }).click();
  await expect(page.getByTestId('page-claude')).toBeVisible();
  // The session links back to its task.
  const chip = page.getByTestId('chat').getByTestId('xlink-task');
  await expect(chip).toHaveText(/^DEV-\d+$/, { timeout: 10_000 });
  await expect(page.locator('.chat-title')).toContainText(/DEV-\d+ Write release notes/);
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
