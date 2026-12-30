// README screenshots: `pnpm --filter @devhub/web screenshots` (playwright.screenshots.config.ts).
// Fills every page through the fake services and saves docs/screenshots/<page>.png. Everything
// shown is made up: fake Notion / Google / GitHub / Telegram, the fake Claude SDK, a generated
// git repo and a local echo server for the API page.
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { createServer, type Server } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test, type Page } from '@playwright/test';
import { makeFixtureRepo } from '../../../scripts/make-fixture-repo.mjs';
import { E2E_TOKEN, sprintSinceLastWeek } from '../playwright.config';
import { SCREENSHOT_DAY, SCREENSHOT_FAKES } from '../playwright.screenshots.config';

test.skip(!process.env.DEVHUB_SCREENSHOTS, 'README screenshots run with `pnpm screenshots`');

const OUT = fileURLToPath(new URL('../../../docs/screenshots', import.meta.url));
const FIX = fileURLToPath(new URL('../../../crates/devhub-core/tests/fixtures', import.meta.url));
const headers = { 'x-devhub-token': E2E_TOKEN, 'content-type': 'application/json' };
const NOTION = {
  token: 'secret_fake_notion_token',
  tasksDs: '11111111-1111-4111-8111-111111111111',
  projectsDs: '22222222-2222-4222-8222-222222222222',
  leaveDs: '33333333-3333-4333-8333-333333333333',
  otDs: '44444444-4444-4444-8444-444444444444',
};
const ALEX = 'aaaaaaaa-0000-4000-8000-000000000001';
const TELEGRAM_TOKEN = '123456789:AAFakeTokenForDevHubTestsOnly0000000';
let echo: Server;
let base = '';

test.beforeAll(async () => {
  mkdirSync(OUT, { recursive: true });
  echo = createServer((req, res) => {
    let body = '';
    req.on('data', (d: Buffer) => (body += d));
    req.on('end', () => {
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(
        JSON.stringify({
          ok: true,
          user: { id: 42, name: 'Alex', email: 'alex@example.com', role: 'developer' },
          token: 'eyJhbGciOi…(sample)',
          expiresIn: 3600,
          request: { method: req.method, url: req.url, body: body ? JSON.parse(body) : null },
        }),
      );
    });
  });
  await new Promise<void>((r) => echo.listen(0, '127.0.0.1', () => r()));
  base = `http://127.0.0.1:${(echo.address() as { port: number }).port}`;
});

test.afterAll(() => echo.close());

/** Dark theme and English, before any page script runs. */
test.beforeEach(async ({ context }) => {
  // The same day and time as the fake services.
  await context.clock.setFixedTime(new Date(`${SCREENSHOT_DAY}T13:20:00`));
  await context.addInitScript(() => {
    localStorage.setItem('devhub.theme', JSON.stringify({ state: { theme: 'dark' }, version: 0 }));
    if (!localStorage.getItem('devhub.lang'))
      localStorage.setItem('devhub.lang', JSON.stringify({ state: { lang: 'en' }, version: 0 }));
  });
});

async function open(page: Page, path: string) {
  await page.goto(`${path}#token=${E2E_TOKEN}`);
}

/** Lets fonts, charts and lazy panes settle, moves the mouse away, then saves the page. */
async function shot(page: Page, name: string) {
  await page.mouse.move(1430, 890);
  // Toasts ("Claim saved", "Imported …") fade on their own; wait so they are not in the picture.
  await expect(page.locator('.toast')).toHaveCount(0, { timeout: 15_000 });
  await page.waitForLoadState('networkidle').catch(() => undefined);
  await page.evaluate(() => document.fonts.ready);
  await page.waitForTimeout(700);
  await page.screenshot({ path: join(OUT, `${name}.png`) });
}

const SERVICES = ['notion', 'google', 'github', 'telegram'] as const;

/** The keychain outlives the data folder: start clean and leave no fake tokens behind. */
async function disconnectAll(page: Page) {
  await open(page, '/connections');
  for (const s of SERVICES) {
    const card = page.getByTestId('page-connections').getByTestId(`conn-${s}`);
    await expect(card).toHaveAttribute('data-state', /on|off|pending/);
    if ((await card.getAttribute('data-state')) !== 'off') {
      await card.getByRole('button', { name: 'Disconnect' }).click();
      await expect(card).toHaveAttribute('data-state', 'off');
    }
  }
}

test.afterAll(async ({ browser }) => {
  const page = await browser.newPage();
  await disconnectAll(page).catch(() => undefined);
  await page.close();
});

test('README screenshots', async ({ page, context, request }) => {
  // The page is up before the core is.
  await expect
    .poll(async () => (await request.get('/api/dashboard/config', { headers })).status(), {
      timeout: 60_000,
    })
    .toBe(200);
  await request.patch('/api/settings', {
    headers,
    data: { language: 'en' },
  });
  const config = await (await request.get('/api/dashboard/config', { headers })).json();
  expect(
    (
      await request.put('/api/dashboard/config', {
        headers,
        data: { ...config, ...sprintSinceLastWeek() },
      })
    ).ok(),
  ).toBe(true);

  await test.step('connect the fake services', async () => {
    await disconnectAll(page);
    const notion = page.getByTestId('page-connections').getByTestId('conn-notion');
    await notion.getByLabel('Notion token').fill(NOTION.token);
    await notion.getByRole('button', { name: 'Connect Notion' }).click();
    await expect(notion).toHaveAttribute('data-state', 'on');
    const put = await request.put('/api/tasks/mapping', {
      headers,
      data: {
        tasks: {
          dataSourceId: NOTION.tasksDs,
          title: 'title',
          status: 'p-status',
          assignee: 'p-assignee',
          due: 'p-due',
          project: 'p-project',
          difficulty: 'p-diff',
          taskId: 'p-id',
        },
        projects: NOTION.projectsDs,
        leave: NOTION.leaveDs,
        ot: NOTION.otDs,
      },
    });
    expect(put.ok()).toBe(true);
    expect((await request.post('/api/tasks/sync', { headers, data: { full: true } })).ok()).toBe(
      true,
    );
    // Alex's work of the last weeks: test results and new scope written in the tasks. A status
    // alone gives no hours or points.
    const { tasks } = (await (await request.get('/api/tasks/board', { headers })).json()) as {
      tasks: { id: string; title: string }[];
    };
    const task = (title: string) => tasks.find((t) => t.title === title)!.id;
    const [auth, csv] = [task('Refactor auth middleware'), task('Add export to CSV')];
    for (let ago = 42; ago >= 0; ago--) {
      const day = new Date(`${SCREENSHOT_DAY}T12:00:00`);
      day.setDate(day.getDate() - ago);
      const wrote = [[], [csv], [csv, auth], [auth], [auth], [auth, csv], []][day.getDay()]!;
      for (const id of wrote)
        await request.post(`${SCREENSHOT_FAKES}/_control/notion/body`, {
          data: { id, by: ALEX, at: day.toISOString() },
        });
    }

    const google = page.getByTestId('page-connections').getByTestId('conn-google');
    const popupP = context.waitForEvent('page');
    await google.getByRole('button', { name: 'Sign in with Google' }).click();
    const popup = await popupP;
    await expect(popup.locator('body')).toContainText('Google connected');
    await popup.close();
    await expect(google).toHaveAttribute('data-state', 'on');

    const github = page.getByTestId('page-connections').getByTestId('conn-github');
    await github.getByTestId('github-connect').click();
    await expect(github).toHaveAttribute('data-state', 'on');

    const tg = page.getByTestId('page-connections').getByTestId('conn-telegram');
    await tg.getByLabel('Telegram Bot token').fill(TELEGRAM_TOKEN);
    await tg.getByRole('button', { name: 'Connect bot' }).click();
    const code = (await tg.getByTestId('tg-code').innerText()).replace(/\s/g, '');
    const say = (text: string) =>
      request.post('/api/telegram/fake/say', { headers, data: { text, from: 'owner' } });
    await say(code);
    await expect(tg).toHaveAttribute('data-state', 'on');
    for (const cmd of ['/help', '/today', '/tasks'])
      await say(cmd).then(() => page.waitForTimeout(300));
  });

  // Block outside pages (Meet links, avatars) so nothing leaves the machine.
  await context.route(/^https:\/\/(?!127\.0\.0\.1)/, (r) => r.fulfill({ status: 204, body: '' }));

  await test.step('git', async () => {
    const root = join(mkdtempSync(join(tmpdir(), 'devhub-screens-git-')), 'acme-orders');
    const { repo } = makeFixtureRepo(root);
    const git = (...args: string[]) =>
      execFileSync('git', args, {
        cwd: repo,
        env: { PATH: process.env.PATH, HOME: root, GIT_CONFIG_NOSYSTEM: '1' },
      });
    git('remote', 'set-url', 'origin', 'git@github.com:acme/app.git');
    git('branch', 'feature/login');
    await open(page, '/git');
    const picker = page.getByLabel('Choose repo');
    const field = page.getByLabel('Repo path');
    await expect(picker.or(field)).toBeVisible();
    if (await picker.isVisible()) await picker.selectOption('add');
    await field.fill(repo);
    await field.press('Enter');
    await expect(field).toBeHidden();
    const rows = page.getByTestId('commit-list').locator('[data-sha]');
    await rows.nth(1).click();
    await expect(page.getByTestId('commit-detail')).toBeVisible();
    await shot(page, 'git');
  });

  await test.step('api', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'devhub-screens-api-'));
    const col = JSON.parse(readFileSync(join(FIX, 'postman-collection.json'), 'utf8')) as {
      info: { name: string };
    };
    col.info.name = 'Customer Portal';
    const env = JSON.parse(readFileSync(join(FIX, 'postman-environment.json'), 'utf8')) as {
      values: { key: string; value: string }[];
    };
    env.values.find((v) => v.key === 'baseUrl')!.value = `${base}/api/v1`;
    const files = [join(dir, 'c.postman_collection.json'), join(dir, 'e.postman_environment.json')];
    writeFileSync(files[0]!, JSON.stringify(col));
    writeFileSync(files[1]!, JSON.stringify(env));

    await open(page, '/collections');
    await page.getByRole('button', { name: 'Import' }).first().click();
    await page.getByLabel('Postman file').setInputFiles(files);
    await page.keyboard.press('Escape');
    const c = page.getByTestId('collection-Customer Portal');
    await c.getByRole('treeitem', { name: /Auth/ }).first().click();
    await c.getByRole('treeitem', { name: /Login/ }).click();
    await page.getByLabel('Environment', { exact: true }).selectOption('Staging');
    await page.getByTestId('send').click();
    await expect(page.getByTestId('resp-status')).toHaveText('200 OK');
    await shot(page, 'api');
  });

  await test.step('claude', async () => {
    const dir = realpathSync(mkdtempSync(join(tmpdir(), 'devhub-screens-')));
    const proj = join(dir, 'acme-orders');
    mkdirSync(proj);
    writeFileSync(join(proj, 'app.ts'), 'export const limit = 5;\n');
    await open(page, '/claude');
    await page.getByRole('button', { name: '+ Add' }).click();
    await page.getByLabel('Project folder path').fill(proj);
    await page.getByLabel('Project folder path').press('Enter');
    await expect(page.getByRole('button', { name: '+ New session' })).toBeVisible();
    await page.getByRole('listitem').filter({ hasText: 'auth module' }).click();
    const box = page.getByLabel('Message to Claude');
    await box.fill('plan');
    await box.press('Enter');
    await expect(page.getByTestId('todos')).toContainText('Write tests');
    for (const text of ['edit app.ts limit = 5 => limit = 9', 'ask']) {
      await box.fill(text);
      await box.press('Enter');
      if (text !== 'ask')
        await expect(page.locator('.tools-h').last()).toContainText('Edited app.ts');
    }
    await expect(page.getByText('Which base branch?').first()).toBeVisible();
    // Tall enough for the folded tool calls above the question.
    const size = page.viewportSize()!;
    await page.setViewportSize({ ...size, height: size.height + 260 });
    await shot(page, 'claude');
    await page.setViewportSize(size);
  });

  await test.step('say who the user is', async () => {
    await open(page, '/dashboard');
    // Each click is saved in the core before the next one, and before another page loads.
    const saved = async (click: () => Promise<void>) => {
      const done = page.waitForResponse((r) => r.url().endsWith('/api/settings') && r.ok());
      await click();
      await done;
    };
    await page.getByTestId('person-picker').click();
    await saved(() => page.getByRole('menuitemradio', { name: 'Alex' }).click());
    const me = page.getByTestId('ov-note').getByRole('button', { name: 'This is me' });
    await saved(() => me.click());
    await expect(me).toBeHidden();
    // Now DevHub knows whose texts to look for.
    for (const path of ['/api/tasks/sync', '/api/dashboard/rescan'])
      expect((await request.post(path, { headers, data: {} })).ok()).toBe(true);
  });

  for (const [path, name, ready] of [
    ['/tasks', 'tasks', 'task-card'],
    ['/calendar', 'calendar', 'cal-event'],
    ['/timesheet', 'timesheet', ''],

    ['/telegram', 'telegram', 'tg-log'],
    ['/dashboard', 'dashboard', ''],
    ['/connections', 'connections', 'conn-telegram'],
    ['/', 'home', 'stat-next-meeting'],
  ] as const) {
    await test.step(name, async () => {
      await open(page, path);
      if (ready) await expect(page.getByTestId(ready).first()).toBeVisible();
      if (name === 'telegram')
        await expect(page.getByTestId('tg-daily-next')).toContainText('would go out');
      if (name === 'dashboard') await page.getByRole('radio', { name: 'Sprint points' }).click();
      await shot(page, name);
    });
  }

  await test.step('home in Thai, light theme', async () => {
    await open(page, '/');
    await page.getByTestId('lang-switch').getByRole('button', { name: 'ไทย' }).click();
    await page.getByRole('radio', { name: 'สว่าง' }).click();
    await shot(page, 'home-th-light');
    // Leave the fake app as it started (English, dark).
    await page.getByRole('radio', { name: 'มืด' }).click();
    await page.getByTestId('lang-switch').getByRole('button', { name: 'EN' }).click();
  });
});
