import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { makeFixtureRepo } from '../../../scripts/make-fixture-repo.mjs';
import { E2E_TOKEN, pickedFolder } from '../playwright.config';

test.describe.configure({ mode: 'serial' });

let root = '';
let repo = '';

/** Run git in the fixture repo with the fixture's isolated config. */
function git(args: string[]): string {
  return execFileSync('git', args, {
    cwd: repo,
    encoding: 'utf8',
    env: {
      PATH: process.env.PATH,
      HOME: root,
      GIT_CONFIG_NOSYSTEM: '1',
      GIT_CONFIG_GLOBAL: join(root, 'gitconfig'),
      GIT_AUTHOR_NAME: 'E2E',
      GIT_AUTHOR_EMAIL: 'e2e@example.com',
      GIT_COMMITTER_NAME: 'E2E',
      GIT_COMMITTER_EMAIL: 'e2e@example.com',
    },
  });
}

test.beforeAll(() => {
  root = join(mkdtempSync(join(tmpdir(), 'devhub-e2e-git-')), 'fx');
  ({ repo } = makeFixtureRepo(root));
});

async function openRepo(page: Page) {
  await page.goto(`/git#token=${E2E_TOKEN}`);
  const picker = page.getByLabel('Choose repo');
  const field = page.getByLabel('Repo path');
  await expect(picker.or(field)).toBeVisible();
  // Each browser project adds its own fixture copy; earlier ones may already be listed.
  if (await picker.isVisible()) await picker.selectOption('add');
  await field.fill(repo);
  await field.press('Enter');
  // Wait for the add to finish: until then the page may still show another repo.
  await expect(field).toBeHidden();
  await expect(page.getByTestId('commit-list').locator('[data-sha]').first()).toBeVisible();
}

const rows = (page: Page) => page.getByTestId('commit-list').locator('[data-sha]');

test('history matches git log order, with branches and ahead/behind', async ({ page }) => {
  await openRepo(page);
  const expected = git(['log', '--all', '--topo-order', '--format=%H']).trim().split('\n');
  await expect(rows(page)).toHaveCount(expected.length);
  const shown = await rows(page).evaluateAll((els) => els.map((e) => e.getAttribute('data-sha')));
  expect(shown).toEqual(expected);

  const branch = (name: string) => page.locator('.branch', { hasText: name }).first();
  await expect(branch('main')).toContainText('↑1');
  await expect(branch('fix/DEV-139')).toContainText('merged');
  await expect(page.getByText('v1.0.0').first()).toBeVisible();

  // HEAD is selected first and its diff is rendered by CodeMirror.
  const detail = page.getByTestId('commit-detail');
  await expect(detail).toContainText('feat(auth): validate refresh token');
  await expect(detail.getByTestId('cm-diff').locator('.cm-editor')).toBeVisible();
});

test('the picked branch stays marked; rows show message, author, time; fields can be hidden', async ({
  page,
}) => {
  await openRepo(page);
  const branch = (name: string) => page.locator('.branch', { hasText: name }).first();
  await branch('fix/DEV-139').click();
  await rows(page).filter({ hasText: 'refactor: rename util' }).click();
  // Focus is on the commit list now; the branch is still marked.
  await expect(branch('fix/DEV-139')).toHaveClass(/\bon\b/);
  await expect(page.locator('.branch.on')).toHaveCount(1);

  const first = rows(page).first();
  await expect(first.locator('.text')).toBeVisible();
  await expect(first.locator('.who')).toBeVisible();
  await expect(first.locator('.when')).toBeVisible();

  // Narrow window: the message gives way first, then the author; the time stays whole.
  await page.setViewportSize({ width: 900, height: 800 });
  const fits = async (sel: string) =>
    first.evaluate((row, s) => {
      const el = row.querySelector(s) as HTMLElement | null;
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return (
        r.right <= row.getBoundingClientRect().right + 0.5 && el.scrollWidth <= el.clientWidth + 1
      );
    }, sel);
  await expect.poll(() => fits('.when')).toBe(true);

  // Hide the author, then everything.
  await page.getByRole('button', { name: /^Show: all/ }).click();
  await page.getByRole('checkbox', { name: 'Author' }).uncheck();
  await expect(first.locator('.who')).toHaveCount(0);
  await expect(page.getByRole('button', { name: /^Show: 2\/3/ })).toBeVisible();
  await page.getByRole('button', { name: 'Hide all' }).click();
  await expect(first.locator('.text, .who, .when')).toHaveCount(0);
  await page.getByRole('button', { name: 'Show all' }).click();
  await expect(first.locator('.who')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('checkbox', { name: 'Author' })).toBeHidden();
});

test('the three columns resize sideways, stay that way, and fit a narrow window', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await openRepo(page);
  const layout = page.locator('.git-layout');
  const left = async () => Number(await layout.getAttribute('data-left'));
  const right = async () => Number(await layout.getAttribute('data-right'));
  expect([await left(), await right()]).toEqual([220, 420]);

  // Drag the branch list wider and the detail wider (its splitter moves left).
  const drag = async (side: 'left' | 'right', dx: number) => {
    const b = (await page.locator(`.splitter[data-side="${side}"]`).boundingBox())!;
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
    await page.mouse.down();
    await page.mouse.move(b.x + b.width / 2 + dx, b.y + b.height / 2, { steps: 5 });
    await page.mouse.up();
  };
  await drag('left', 80);
  await drag('right', -100);
  await expect.poll(left).toBe(300);
  await expect.poll(right).toBe(520);
  // Height never changes.
  const h = (await page.locator('[data-testid="history"]').boundingBox())!.height;
  await page.reload();
  await expect(rows(page).first()).toBeVisible();
  expect([await left(), await right()]).toEqual([300, 520]);
  expect((await page.locator('[data-testid="history"]').boundingBox())!.height).toBeCloseTo(h, 0);

  // Keyboard, then double-click to go back to the default.
  await page.locator('.splitter[data-side="left"]').focus();
  await page.keyboard.press('ArrowLeft');
  await expect.poll(left).toBe(284);
  await page.locator('.splitter[data-side="left"]').dblclick();
  await expect.poll(left).toBe(220);
  await expect.poll(right).toBe(420);

  // A narrow window shrinks the sides so History keeps room.
  await page.setViewportSize({ width: 900, height: 800 });
  const mid = page.locator('[data-testid="history"]');
  await expect.poll(async () => (await mid.boundingBox())!.width).toBeGreaterThanOrEqual(259);
});

test('a graph with many lanes leaves room for the message', async ({ page }) => {
  await page.setViewportSize({ width: 1360, height: 860 });
  await openRepo(page);
  const row = rows(page).filter({ hasText: 'refactor: rename util' });
  // The fixture has few lanes: give the graph the width of 24 (the most that is drawn).
  const measure = () =>
    row.evaluate((el) => {
      el.querySelector('.gcell')!.setAttribute('width', '396');
      const box = (s: string) => el.querySelector(s)!.getBoundingClientRect();
      const r = el.getBoundingClientRect();
      const room = r.width - parseFloat(getComputedStyle(el).paddingRight);
      return { room, msg: box('.msg').width, over: box('.when').right - r.right };
    });
  for (const width of [1360, 960]) {
    await page.setViewportSize({ width, height: 860 });
    const m = await measure();
    expect(m.msg).toBeGreaterThanOrEqual(m.room * 0.3 - 1);
    expect(m.over).toBeLessThanOrEqual(0);
  }
});

test('rename and binary file in a commit; split view', async ({ page }) => {
  await openRepo(page);
  await rows(page).filter({ hasText: 'refactor: rename util' }).click();
  const detail = page.getByTestId('commit-detail');
  await expect(detail).toContainText('src/util.ts → src/helpers.ts');
  await expect(detail.getByTestId('file-diff').filter({ hasText: 'logo.png' })).toContainText(
    /binary/i,
  );

  await rows(page).filter({ hasText: 'add login rate limit' }).click();
  await detail.getByRole('radio', { name: 'Split' }).click();
  await expect(detail.locator('.cm-mergeView')).toBeVisible();
  await detail.getByRole('radio', { name: 'Unified' }).click();
  await expect(detail.locator('.cm-mergeView')).toHaveCount(0);
});

test('click a file to see only its diff, step through, back to all', async ({ page }) => {
  await openRepo(page);
  await rows(page).filter({ hasText: 'refactor: rename util' }).click();
  const detail = page.getByTestId('commit-detail');
  const picks = detail.getByTestId('file-pick');
  await expect(detail).toContainText('src/util.ts → src/helpers.ts');
  await expect(picks.first()).toBeVisible();
  const total = await picks.count();
  expect(total).toBeGreaterThan(1);
  await expect(detail.getByTestId('file-diff')).toHaveCount(total);

  await picks.nth(1).click();
  await expect(picks.nth(1)).toHaveAttribute('aria-pressed', 'true');
  await expect(detail.getByTestId('file-diff')).toHaveCount(1);
  await expect(detail.getByTestId('file-pick-pos')).toHaveText(`File 2/${total}`);

  await detail.getByRole('button', { name: 'Previous file' }).click();
  await expect(detail.getByTestId('file-pick-pos')).toHaveText(`File 1/${total}`);
  await expect(picks.nth(0)).toHaveAttribute('aria-pressed', 'true');
  await expect(detail.getByTestId('file-diff')).toHaveCount(1);

  await detail.getByTestId('file-pick-all').click();
  await expect(detail.getByTestId('file-diff')).toHaveCount(total);

  // Clicking the selected file again also goes back to all files.
  await picks.nth(0).click();
  await expect(detail.getByTestId('file-diff')).toHaveCount(1);
  await picks.nth(0).click();
  await expect(detail.getByTestId('file-diff')).toHaveCount(total);
});

test('compare the current branch with main', async ({ page }) => {
  await openRepo(page);
  await page.getByRole('button', { name: 'Compare with main' }).click();
  const panel = page.getByTestId('compare-panel');
  await expect(panel).toContainText('2 new commits');
  await expect(panel).toContainText('4 behind');
  await expect(page.getByTestId('compare-diff')).toContainText('src/auth.ts');
  await panel.getByRole('button', { name: 'Close' }).click();
  await expect(page.getByTestId('compare-panel')).toHaveCount(0);
});

test('search by author, SHA and path', async ({ page }) => {
  await openRepo(page);
  const box = page.getByLabel('Search commits');
  const field = page.getByLabel('Search in');

  await field.selectOption('author');
  await box.fill('kim');
  await box.press('Enter');
  await expect(rows(page)).toHaveCount(1);
  await expect(rows(page).first()).toContainText('refactor: rename util');

  const sha = git(['rev-parse', '--short', 'main~1']).trim();
  await field.selectOption('sha');
  await box.fill(sha);
  await box.press('Enter');
  await expect(rows(page)).toHaveCount(1);

  await field.selectOption('path');
  await box.fill('auth.ts');
  await box.press('Enter');
  await expect(rows(page)).toHaveCount(2);

  await box.press('Escape');
  await expect(rows(page)).toHaveCount(Number(git(['rev-list', '--all', '--count']).trim()));
});

test('file history and blame', async ({ page }) => {
  await openRepo(page);
  const detail = page.getByTestId('commit-detail');
  await expect(detail).toContainText('validate refresh token');
  await detail.getByTestId('file-diff').getByRole('button', { name: 'Blame' }).click();
  const dialog = page.getByTestId('file-view');
  await expect(dialog.locator('.blame-row')).toHaveCount(4);
  await expect(dialog.getByTestId('blame')).toContainText('Claude');
  await dialog.getByRole('radio', { name: 'History' }).click();
  await expect(dialog.getByTestId('file-history')).toContainText('2 commit');
  // Clicking a history entry jumps to that commit.
  await dialog.getByRole('button', { name: /add login rate limit/ }).click();
  await expect(dialog).toBeHidden();
  await expect(detail).toContainText('feat(auth): add login rate limit');
});

test('a new commit on disk shows up without a reload', async ({ page }) => {
  await openRepo(page);
  const count = () => Number(git(['rev-list', '--all', '--count']).trim());
  await expect(rows(page)).toHaveCount(count());
  writeFileSync(join(repo, 'NOTES.md'), 'live update\n');
  git(['add', '-A']);
  git(['commit', '-q', '-m', 'docs: live update from e2e']);
  await expect(rows(page)).toHaveCount(count(), { timeout: 10_000 });
  await expect(rows(page).first()).toContainText('docs: live update from e2e');
});

// Last: takes the fixture repo off the list again. The question is the app's own, since the
// desktop webview has no window.confirm.
test('removing a repo from the list asks first and keeps the files', async ({ page }) => {
  await openRepo(page);
  await page.getByRole('button', { name: 'Remove repo from list' }).click();
  const box = page.getByTestId('confirm');
  await expect(box).toContainText('No files on disk are deleted');
  await box.getByRole('button', { name: 'Cancel' }).click();
  await expect(page.getByTestId('commit-list').locator('[data-sha]').first()).toBeVisible();
  await page.getByRole('button', { name: 'Remove repo from list' }).click();
  await box.getByRole('button', { name: 'Remove' }).click();
  await expect(box).toBeHidden();
  await expect(page.locator(`option:text-is("${repo}")`)).toHaveCount(0);
  expect(git(['status', '--porcelain'])).toBeDefined();
});

test('a repo is added by choosing its folder in the system window', async ({ page }, info) => {
  const dir = pickedFolder(info.project.name);
  mkdirSync(dir, { recursive: true });
  execFileSync('git', ['init', '-q', '-b', 'main', dir]);
  await page.goto(`/git#token=${E2E_TOKEN}`);
  const picker = page.getByLabel('Choose repo');
  const choose = page.getByRole('button', { name: 'Choose folder…' });
  await expect(picker.or(choose).first()).toBeVisible();
  if (await picker.isVisible()) await picker.selectOption('add');
  await choose.click();
  await expect(page.getByText('Added picked')).toBeVisible();
});

test('clones a repo from a URL, shows why one fails, and stops', async ({ page }) => {
  const web = mkdtempSync(join(tmpdir(), 'devhub-e2e-web-'));
  const into = mkdtempSync(join(tmpdir(), 'devhub-e2e-into-'));
  git(['clone', '-q', '--bare', '.', join(web, 'portal.git')]);
  git(['--git-dir', join(web, 'portal.git'), 'update-server-info']);
  const server = createServer((req, res) => {
    const path = new URL(req.url!, 'http://x').pathname;
    if (path.startsWith('/slow')) return; // never answers
    const file = join(web, path);
    if (existsSync(file)) res.end(readFileSync(file));
    else res.writeHead(404).end();
  });
  await new Promise<void>((r) => server.listen(0, '127.0.0.1', r));
  const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  try {
    await openRepo(page);
    const openForm = async () => {
      await page.getByLabel('Choose repo').selectOption('add');
      await page.getByRole('radio', { name: 'Clone from URL' }).click();
    };
    const url = page.getByLabel('Repo URL');
    const clone = page.getByRole('button', { name: 'Clone', exact: true });
    await openForm();
    await expect(page.getByLabel('Put it in')).not.toHaveValue(''); // next to the open repo
    await page.getByLabel('Put it in').fill(into);

    await url.fill('https://token@github.com/acme/portal');
    await clone.click();
    await expect(page.getByRole('alert')).toContainText('gh auth login');

    await url.fill(`${base}/slow/big.git`);
    await clone.click();
    await expect(page.getByTestId('cloning')).toContainText('big');
    // Closing the window does not end it; opening it again shows it.
    await page.keyboard.press('Escape');
    await page.getByLabel('Choose repo').selectOption('add');
    await expect(page.getByTestId('cloning')).toContainText('big');
    await page.getByRole('button', { name: 'Stop', exact: true }).click();
    await expect(page.getByTestId('cloning')).toHaveCount(0);
    expect(existsSync(join(into, 'big'))).toBe(false);

    await page.getByRole('radio', { name: 'Clone from URL' }).click();
    await page.getByLabel('Put it in').fill(into);
    await url.fill(`${base}/portal.git`);
    await clone.click();
    await expect(page.getByText('Cloned portal')).toBeVisible();
    await expect(page.getByLabel('Choose repo').locator('option:checked')).toHaveText('portal');
    expect(existsSync(join(into, 'portal', '.git'))).toBe(true);
  } finally {
    server.closeAllConnections();
    server.close();
  }
});
