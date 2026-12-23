import { execFileSync } from 'node:child_process';
import { mkdtempSync, realpathSync, writeFileSync } from 'node:fs';
import { createServer, type Server } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { E2E_TOKEN } from '../playwright.config';

// Pentest: hostile text from every untrusted source (commit messages, author
// names, branch and file names, file contents, API responses and headers, chat text) is shown
// as text and never runs. Each payload sets window.__xss if it ever executes.
test.describe.configure({ mode: 'serial' });

const PAYLOADS = [
  `<img src=x onerror="window.__xss='img'">`,
  `<svg onload="window.__xss='svg'"></svg>`,
  `"><script>window.__xss='script'</script>`,
  `<iframe src="javascript:window.__xss='iframe'"></iframe>`,
  `<a href="javascript:window.__xss='href'">click me</a>`,
  `{{constructor.constructor('window.__xss="template"')()}}`,
  `<details open ontoggle="window.__xss='toggle'">`,
];

let repo = '';
let echo: Server;
let base = '';

test.beforeAll(async () => {
  repo = realpathSync(mkdtempSync(join(tmpdir(), 'devhub-e2e-xss-')));
  const git = (...a: string[]) =>
    execFileSync('git', a, {
      cwd: repo,
      env: {
        PATH: process.env.PATH,
        HOME: repo,
        GIT_CONFIG_NOSYSTEM: '1',
        GIT_AUTHOR_NAME: `<img src=x onerror="window.__xss='author'">`,
        GIT_AUTHOR_EMAIL: 'x@example.com',
        GIT_COMMITTER_NAME: 'E2E',
        GIT_COMMITTER_EMAIL: 'e2e@example.com',
      },
    });
  git('init', '-q', '-b', 'main');
  writeFileSync(join(repo, 'README.md'), '# demo\n');
  git('add', '.');
  git('commit', '-q', '-m', 'init');
  git('checkout', '-q', '-b', `feature/<svg-onload=window.__xss=1>`);
  writeFileSync(join(repo, `<img src=x onerror=window.__xss=2>.html`), PAYLOADS.join('\n') + '\n');
  git('add', '.');
  git('commit', '-q', '-m', `xss: ${PAYLOADS[0]}`, '-m', PAYLOADS.join('\n'));
  git('tag', `v<b>1</b>`);

  echo = createServer((req, res) => {
    if (req.url?.includes('/html')) {
      res.writeHead(200, { 'content-type': 'text/html' });
      return res.end(
        `<h1 id="t">preview</h1>${PAYLOADS.join('')}<script>parent.__xss='frame'</script>`,
      );
    }
    res.writeHead(200, {
      'content-type': 'application/json',
      'x-evil': `<img src=x onerror="window.__xss='header'">`,
    });
    res.end(JSON.stringify({ payloads: PAYLOADS, html: PAYLOADS.join('') }));
  });
  await new Promise<void>((r) => echo.listen(0, '127.0.0.1', () => r()));
  base = `http://127.0.0.1:${(echo.address() as { port: number }).port}`;
});

test.afterAll(() => {
  echo?.close();
});

async function guard(page: Page) {
  const dialogs: string[] = [];
  page.on('dialog', (d) => {
    dialogs.push(d.message());
    void d.dismiss();
  });
  return {
    async check() {
      const hit = await page.evaluate(() => (window as unknown as { __xss?: unknown }).__xss);
      expect(hit, 'a payload ran').toBeUndefined();
      expect(dialogs).toEqual([]);
      // No payload became a real element in the app's own document.
      const injected = await page.evaluate(
        () =>
          document.querySelectorAll(
            'img[src="x"], svg[onload], [onerror], [ontoggle], iframe[src^="javascript"], a[href^="javascript"]',
          ).length,
      );
      expect(injected).toBe(0);
    },
  };
}

test('git: hostile commit messages, authors, branches, tags and file names stay text', async ({
  page,
}) => {
  const g = await guard(page);
  await page.goto(`/git#token=${E2E_TOKEN}`);
  const picker = page.getByLabel('Choose repo');
  const field = page.getByLabel('Repo path');
  await expect(picker.or(field)).toBeVisible();
  if (await picker.isVisible()) await picker.selectOption('add');
  await field.fill(repo);
  await field.press('Enter');
  await expect(field).toBeHidden();
  const list = page.getByTestId('commit-list');
  await expect(list).toContainText(`xss: ${PAYLOADS[0]}`);
  await expect(page.getByText('feature/<svg-onload=window.__xss=1>').first()).toBeVisible();
  await list.locator('[data-sha]').filter({ hasText: 'xss:' }).click();
  const detail = page.getByTestId('commit-detail');
  await expect(detail).toContainText(PAYLOADS[2]!);
  await expect(detail).toContainText(`<img src=x onerror=window.__xss=2>.html`);
  await expect(detail.getByTestId('cm-diff').locator('.cm-editor').first()).toBeVisible();
  await expect(detail.getByTestId('cm-diff').first()).toContainText('onload');
  await g.check();
});

test('API: hostile JSON, headers and HTML responses never run', async ({ page }) => {
  const g = await guard(page);
  await page.goto(`/collections#token=${E2E_TOKEN}`);
  await page.getByRole('button', { name: 'New request' }).first().click();
  await page.getByLabel('URL', { exact: true }).fill(`${base}/json`);
  await page.getByTestId('send').click();
  await expect(page.getByTestId('resp-status')).toHaveText('200 OK');
  const panel = page.getByTestId('response-panel');
  await expect(panel).toContainText('onerror');
  await panel.getByRole('radio', { name: /^Headers/ }).click();
  await expect(panel).toContainText(`window.__xss='header'`);
  await g.check();

  await panel.getByRole('radio', { name: 'Body' }).click();
  await page.getByLabel('URL', { exact: true }).fill(`${base}/html`);
  await page.getByTestId('send').click();
  const frame = page.locator('iframe[title="HTML preview"]');
  await expect(frame).toHaveAttribute('sandbox', '');
  await expect(frame.contentFrame().locator('#t')).toHaveText('preview');
  // Scripts are off inside the sandbox, so nothing reached the app either.
  await g.check();
});

test('Claude: hostile prompt text is shown as text', async ({ page }) => {
  const g = await guard(page);
  await page.goto(`/claude#token=${E2E_TOKEN}`);
  await expect(page.getByTestId('page-claude')).toBeVisible();
  const proj = page.getByRole('button', { name: /devhub-e2e-xss-/ });
  if (!(await proj.isVisible())) {
    await page.getByRole('button', { name: '+ Add' }).click();
    await page.getByLabel('Project folder path').fill(repo);
    await page.getByLabel('Project folder path').press('Enter');
  }
  await expect(page.getByRole('button', { name: '+ New session' })).toBeVisible();
  await page.getByRole('button', { name: '+ New session' }).click();
  const box = page.getByLabel('Message to Claude');
  await box.fill(PAYLOADS.join(' '));
  await box.press('Enter');
  await expect(page.getByTestId('messages')).toContainText(PAYLOADS[1]!);
  await g.check();
});
