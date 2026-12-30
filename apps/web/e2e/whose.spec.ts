// The person filter (top bar): whose tasks and points Home, Tasks and Dashboard show. Runs after
// tasks.spec.ts and timesheet.spec.ts (alphabetical), which count the fake Notion's own tasks.
import { expect, test, type Page } from '@playwright/test';
import { E2E_TOKEN, fakesUrl } from '../playwright.config';

const FAKE_NOTION_TOKEN = 'secret_fake_notion_token';
const TASKS = '11111111-1111-4111-8111-111111111111';
const [ME, COLLEAGUE] = [1, 2].map((n) => `aaaaaaaa-0000-4000-8000-00000000000${n}`);
const headers = { 'x-devhub-token': E2E_TOKEN, 'content-type': 'application/json' };
// Fake Notion: Alex is the user, Fuse the colleague.
const MINE = ['Refactor auth middleware', 'Add export to CSV', 'Upgrade Node to 24', 'Shared task'];
const THEIRS = ['Big colleague task', 'Small colleague task', 'Shared task'];
const EVERYONE = [...new Set([...MINE, ...THEIRS])];

test.describe.configure({ mode: 'serial' });

let added: string[] = [];
let problems: string[] = [];
test.beforeEach(({ page }) => {
  problems = [];
  // WebKit's words for a request that a reload cut off; it reports them either way.
  const note = (text: string) =>
    text.endsWith('due to access control checks.') || problems.push(text);
  page.on('pageerror', (e) => note(e.message));
  page.on('console', (m) => m.type() === 'error' && note(m.text()));
});
test.afterEach(() => expect(problems).toEqual([]));

const open = (page: Page, path: string) => page.goto(`${path}#token=${E2E_TOKEN}`);
const picker = (page: Page) => page.getByTestId('person-picker');
const personButton = (page: Page) => picker(page).locator('.person-name');

async function pick(page: Page, name: string, only?: string) {
  await picker(page).click();
  const menu = page.getByTestId('person-menu');
  await menu.getByRole('radio', { name: only ? `Only ${only}` : 'All pages' }).click();
  // Saved in the core before the test goes on (or closes the page).
  const saved = page.waitForResponse((r) => r.url().endsWith('/api/settings') && r.ok());
  await menu.getByRole('menuitemradio', { name }).click();
  await saved;
  await expect(menu).toBeHidden();
  await expect(personButton(page)).toHaveText(name);
}

const sorted = (names: string[]) => [...names].sort();
const titles = async (page: Page, selector: string) =>
  sorted((await page.locator(selector).allTextContents()).map((s) => s.trim()));

const expectCards = async (page: Page, names: string[]) => {
  await expect(page.getByTestId('task-card')).toHaveCount(names.length);
  for (const n of names)
    await expect(page.getByTestId('task-card').filter({ hasText: n })).toHaveCount(1);
};
const expectSprint = (page: Page, names: string[]) =>
  expect.poll(() => titles(page, '[data-testid=ov-sprint] .ttl')).toEqual(sorted(names));

/** The points page shows only tasks of this list (the ones worked on so far, which depends on the
 *  weekday), and the summary adds up to the total. */
async function expectPoints(page: Page, names: string[], who: string) {
  const rows = page.getByTestId('pts-table').locator('tbody tr');
  // On a Sunday the fake sprint so far is a Break Down day, a sick day and the weekend: the user
  // has no day with points in it.
  if (who === 'Alex' && new Date().getDay() === 0) {
    await expect(page.getByTestId('page-dashboard')).toContainText('No tasks with hours');
    return;
  }
  await expect
    .poll(async () => {
      const shown = await rows.locator('td:first-child').allTextContents();
      return shown.length > 0 && shown.every((s) => names.some((n) => s.includes(n)));
    })
    .toBe(true);
  const text = await page.getByTestId('pts-summary').locator('pre').innerText();
  const [head, , ...lines] = text.split('\n');
  const total = Number(/total ([\d.]+) points/.exec(head!)![1]);
  expect(head!.includes('· Fuse')).toBe(who === 'Fuse');
  const task = lines.filter((l) => / {2}points$/.test(l));
  expect(task).toHaveLength(await rows.count());
  expect(task.reduce((s, l) => s + Number(l.split(/ {2}/)[1]), 0)).toBeCloseTo(total);
  await expect(page.getByTestId('pts-total')).toContainText(`${total}/ `);
}

const sprintPoints = (page: Page) => page.getByRole('radio', { name: 'Sprint points' }).click();

test.beforeAll(async ({ browser }, info) => {
  const page = await browser.newPage({ baseURL: info.project.use.baseURL });
  const fake = (path: string, data: object) =>
    page.request.post(`${fakesUrl(info.project.name)}/_control/notion/${path}`, { data });
  await open(page, '/connections');
  const card = page.getByTestId('conn-notion');
  await expect(card).toHaveAttribute('data-state', /on|off/);
  if ((await card.getAttribute('data-state')) === 'off') {
    await card.getByLabel('Notion token').fill(FAKE_NOTION_TOKEN);
    await card.getByRole('button', { name: 'Connect Notion' }).click();
    await expect(card).toHaveAttribute('data-state', 'on');
  }
  const put = (path: string, data: object) =>
    page.request
      .put(`/api/tasks/${path}`, { headers, data })
      .then((r) => expect(r.ok()).toBe(true));
  await put('mapping', {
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
    projects: '22222222-2222-4222-8222-222222222222',
    leave: '33333333-3333-4333-8333-333333333333',
    ot: '44444444-4444-4444-8444-444444444444',
  });
  const board = async () =>
    (await (await page.request.get('/api/tasks/board', { headers })).json()) as {
      tasks: { title: string; props: Record<string, { ids?: string[] }> }[];
    };
  const sprint = (await board()).tasks.find((t) => t.title === MINE[0])!.props['p-sprint']!
    .ids![0]!;
  const add = async (title: string, status: string, diff: string, who: string[]) => {
    const res = await fake('add', {
      ds: TASKS,
      props: {
        Name: { title: [{ type: 'text', text: { content: title } }] },
        Status: { status: { id: status } },
        Assignee: { people: who.map((id) => ({ id })) },
        Difficulty: { select: { id: diff } },
        Sprint: { relation: [{ id: sprint }] },
      },
    });
    added.push(((await res.json()) as { id: string }).id);
  };
  await add(THEIRS[0]!, 'st-doing', 'df-4', [COLLEAGUE!]);
  await add(THEIRS[1]!, 'st-review', 'df-2', [COLLEAGUE!]);
  await add('Shared task', 'st-doing', 'df-3', [ME!, COLLEAGUE!]);
  // The board follows Notion's current sprint; nobody is named in the filter.
  await put('filter', {
    on: true,
    conds: [
      {
        kind: 'related',
        propId: 'p-sprint',
        targetPropId: 'p-sprint-status',
        optionIds: ['sp-current'],
      },
    ],
  });
  await page.request.patch('/api/settings', { headers, data: { personFilter: { pages: {} } } });
  // Saving the filter syncs too; ask until a sync that started later has brought them all.
  await expect
    .poll(async () => {
      await page.request.post('/api/tasks/sync', { headers, data: {} });
      return (await board()).tasks.filter((t) => EVERYONE.includes(t.title)).length;
    })
    .toBe(EVERYONE.length);
  await page.close();
});

test.afterAll(async ({ browser }, info) => {
  const page = await browser.newPage({ baseURL: info.project.use.baseURL });
  await page.request.patch('/api/settings', { headers, data: { personFilter: { pages: {} } } });
  await page.request.put('/api/tasks/filter', { headers, data: { on: true, conds: [] } });
  for (const id of added)
    await page.request.post(`${fakesUrl(info.project.name)}/_control/notion/trash`, {
      data: { id },
    });
  added = [];
  await page.request.post('/api/tasks/sync', { headers, data: { full: true } });
  await open(page, '/connections');
  const card = page.getByTestId('conn-notion');
  await card.getByRole('button', { name: 'Disconnect' }).click();
  await expect(card).toHaveAttribute('data-state', 'off');
  await page.close();
});

test('nobody is picked the first time: every task shows', async ({ page }) => {
  await open(page, '/tasks');
  await expect(personButton(page)).toHaveText('Everyone');
  await expectCards(page, EVERYONE);
  await open(page, '/dashboard');
  await expectSprint(page, EVERYONE);
  await sprintPoints(page);
  await expect(page.getByTestId('pts-team')).toBeVisible();
  // Pages without tasks or points have no picker.
  await open(page, '/timesheet');
  await expect(page.getByTestId('page-timesheet')).toBeVisible();
  await expect(picker(page)).toHaveCount(0);
});

test('one pick changes Tasks, Dashboard, points and Home together', async ({ page }) => {
  await open(page, '/tasks');
  await pick(page, 'Fuse');
  await expectCards(page, THEIRS);

  await page.getByTestId('nav-dashboard').click();
  await expect(personButton(page)).toHaveText('Fuse');
  await expectSprint(page, THEIRS);
  // The user's hours and commits are not a colleague's.
  await expect(page.getByTestId('ov-month')).toHaveCount(0);
  await expect(page.getByTestId('ov-commits')).toHaveCount(0);
  await expect(page.getByTestId('ov-open')).toContainText('3');
  await expect(page.getByTestId('ov-leave')).not.toContainText('Sick leave');
  await expect(page.getByTestId('ov-note')).toContainText('does not know which person is you');
  const points = await page.getByTestId('ov-points').locator('.val').innerText();

  await sprintPoints(page);
  await expect(page.getByTestId('pts-team')).toHaveCount(0);
  await expectPoints(page, THEIRS, 'Fuse');
  await expect(page.getByTestId('pts-total').locator('.val')).toContainText(
    points.replace('pt', ''),
  );

  await page.getByTestId('nav-home').click();
  await expect(page.getByTestId('home-points')).toContainText(points.replace('pt', ''));
  await expect(page.getByTestId('page-home')).toContainText('Big colleague task');
  await expect(page.getByTestId('page-home')).not.toContainText('Refactor auth middleware');
  await expect(page.getByTestId('page-home')).toContainText('Your man-hours this month');
});

test('This is me: my hours and commits show for me, and only for me', async ({ page }) => {
  await open(page, '/dashboard');
  await pick(page, 'Alex');
  await expectSprint(page, MINE);
  await expect(page.getByTestId('ov-month')).toHaveCount(0);
  await page.getByTestId('ov-note').getByRole('button', { name: 'This is me' }).click();
  await expect(page.getByTestId('ov-month')).toBeVisible();
  await expect(page.getByTestId('ov-commits')).toBeVisible();
  await expect(page.getByTestId('ov-leave')).toContainText('Sick leave');
  await expect(page.getByTestId('ov-note')).toHaveCount(0);
  await picker(page).click();
  // The user comes first in the list.
  await expect(page.getByRole('menuitemradio').nth(1)).toHaveText(/^Alex\s*you/);
  await page.keyboard.press('Escape');
  await pick(page, 'Fuse');
  await expect(page.getByTestId('ov-note')).toContainText('are yours');
  await expect(page.getByTestId('ov-month')).toHaveCount(0);
});

test('one page can show another person, and everything survives a restart', async ({
  page,
}, info) => {
  // The user has points only for real work. A new status is none; test results written in the
  // text of a task are. Every day of the fake sprint so far (it began 3 days ago), since one of
  // them is the Break Down day, one a sick day and some may be a weekend.
  const { tasks } = (await (await page.request.get('/api/tasks/board', { headers })).json()) as {
    tasks: { id: string; title: string }[];
  };
  const id = tasks.find((t) => t.title === MINE[0])!.id;
  for (const ago of [3, 2, 1, 0]) {
    const day = new Date();
    day.setDate(day.getDate() - ago);
    day.setHours(12, 0, 0, 0);
    await page.request.post(`${fakesUrl(info.project.name)}/_control/notion/body`, {
      data: { id, by: ME, at: day.toISOString() },
    });
  }
  await page.request.post('/api/tasks/sync', { headers, data: {} });
  expect((await page.request.post('/api/dashboard/rescan', { headers })).ok()).toBe(true);
  await open(page, '/dashboard');
  await sprintPoints(page);
  await pick(page, 'Alex', 'Sprint points');
  await expect(picker(page)).toContainText('this page');
  await expectPoints(page, MINE, 'Alex');

  const check = async () => {
    await page.getByTestId('nav-tasks').click();
    await expect(page.getByTestId('page-tasks')).toBeVisible();
    await expect(personButton(page)).toHaveText('Fuse');
    await expectCards(page, THEIRS);
    await page.getByTestId('nav-dashboard').click();
    await expect(page.getByTestId('page-dashboard')).toBeVisible();
    await expect(personButton(page)).toHaveText('Fuse');
    await expectSprint(page, THEIRS);
    await sprintPoints(page);
    await expect(personButton(page)).toHaveText('Alex');
    await expectPoints(page, MINE, 'Alex');
  };
  await check();
  await page.reload();
  await check();
  // The core keeps it: a browser that has never been here shows the same.
  await page.evaluate(() => localStorage.clear());
  await open(page, '/');
  await expect(picker(page)).toBeVisible();
  await page.reload();
  await check();

  // Back to the same person as the other pages.
  await picker(page).click();
  await page.getByRole('button', { name: 'Use the same person as the other pages' }).click();
  await expect(personButton(page)).toHaveText('Fuse');
  await expect(picker(page)).not.toContainText('this page');
  await expectPoints(page, THEIRS, 'Fuse');
});

test('a pick for all pages replaces the ones made per page; Everyone clears it', async ({
  page,
}) => {
  await open(page, '/tasks');
  await pick(page, 'Everyone', 'Tasks');
  await expectCards(page, EVERYONE);
  await page.getByTestId('nav-home').click();
  await expect(personButton(page)).toHaveText('Fuse');
  await pick(page, 'Alex');
  await page.getByTestId('nav-tasks').click();
  await expect(personButton(page)).toHaveText('Alex');
  await expectCards(page, MINE);
  await pick(page, 'Everyone');
  await page.getByTestId('nav-dashboard').click();
  await expect(personButton(page)).toHaveText('Everyone');
  await expectSprint(page, EVERYONE);
});

test('the Tasks filter works along with the person, which wins over its Assignee', async ({
  page,
}) => {
  await open(page, '/tasks');
  await page.getByLabel('Add filter').selectOption({ label: 'Assignee' });
  await page.getByTestId('filter-editor').getByLabel('Alex').check();
  const chip = page.getByTestId('filter-chip').filter({ hasText: 'Assignee: Alex' });
  await expect(chip).toHaveClass(/replaced/);
  await expect(page.getByTestId('filter-editor')).toContainText('Not used now');
  await expectCards(page, EVERYONE);
  await pick(page, 'Fuse');
  await expectCards(page, THEIRS);
  await expect(page.getByTestId('filter-count')).toContainText('Showing 3 of');
  // The search narrows the person's tasks.
  await page.getByLabel('Search tasks').fill('small');
  await expectCards(page, ['Small colleague task']);
  await page.getByLabel('Search tasks').fill('');
  // With the filter off, only the person counts.
  await page.getByTestId('filter-toggle').click();
  await expectCards(page, THEIRS);
  await page.getByTestId('filter-toggle').click();
  // The editor was left open; it comes back with the filter.
  await page.getByRole('button', { name: 'Remove this filter' }).click();
  await expect(chip).toHaveCount(0);
});

test('keyboard, search and Thai', async ({ page }) => {
  await open(page, '/tasks');
  await expect(personButton(page)).toHaveText('Fuse');
  await picker(page).press('Enter');
  const find = page.getByLabel('Find a person');
  await expect(find).toBeFocused();
  await find.fill('nobody at all');
  await expect(page.getByTestId('person-menu')).toContainText('Nobody with that name');
  await find.fill('ALE');
  await find.press('Enter');
  await expect(personButton(page)).toHaveText('Alex');
  await expect(picker(page)).toBeFocused();
  await expectCards(page, MINE);
  // Arrows move through the list; Escape closes without changing anything.
  await picker(page).press('Enter');
  await find.press('ArrowDown');
  await expect(page.getByRole('menuitemradio', { name: 'Everyone' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.getByTestId('person-menu')).toBeHidden();
  await expect(personButton(page)).toHaveText('Alex');
  // Also after a click on a button inside, which takes no focus in WebKit.
  await picker(page).click();
  await page.getByTestId('person-menu').getByRole('radio', { name: 'Only Tasks' }).click();
  await page.keyboard.press('Escape');
  await expect(page.getByTestId('person-menu')).toBeHidden();
  // A click elsewhere closes it too.
  await picker(page).click();
  await page.getByTestId('filter-count').click();
  await expect(page.getByTestId('person-menu')).toBeHidden();

  await page.getByTestId('lang-switch').getByRole('button', { name: 'ไทย' }).click();
  await picker(page).click();
  await expect(page.getByTestId('person-menu')).toContainText('ทุกหน้า');
  await expect(page.getByTestId('person-menu')).toContainText('ทุกคน');
  await page.keyboard.press('Escape');
  await page.getByTestId('lang-switch').getByRole('button', { name: 'EN' }).click();
});

test('switching fast ends on the last pick, on screen and in the core', async ({ page }) => {
  await open(page, '/dashboard');
  await sprintPoints(page);
  for (let i = 0; i < 6; i++) await pick(page, i % 2 ? 'Alex' : 'Fuse');
  await expectPoints(page, MINE, 'Alex');
  await expect
    .poll(async () => {
      const s = (await (await page.request.get('/api/settings', { headers })).json()) as {
        personFilter: { all?: { name: string } };
      };
      return s.personFilter.all?.name;
    })
    .toBe('Alex');
});

test('someone who is gone from Notion can still be changed', async ({ page }) => {
  const gone = { id: 'aaaaaaaa-0000-4000-8000-00000000dead', name: 'Former colleague' };
  await page.request.patch('/api/settings', {
    headers,
    data: { personFilter: { me: ME, all: gone, pages: {} } },
  });
  await open(page, '/tasks');
  await expect(personButton(page)).toHaveText('Former colleague'); // loaded, so a reload is safe
  await page.evaluate(() => localStorage.clear());
  await page.reload();
  await expect(personButton(page)).toHaveText('Former colleague');
  await expect(page.getByTestId('task-card')).toHaveCount(0);
  await page.getByTestId('nav-dashboard').click();
  await expect(page.getByTestId('ov-sprint')).toContainText('No tasks in this sprint');
  await sprintPoints(page);
  await expect(page.getByTestId('pts-summary').locator('pre')).toContainText(/^Sprint \d+ \(total/);
  await expect(page.locator('.pts .tag:empty')).toHaveCount(0);
  await page.getByRole('radio', { name: 'Overview' }).click();
  await pick(page, 'Fuse');
  await expectSprint(page, THEIRS);
});
