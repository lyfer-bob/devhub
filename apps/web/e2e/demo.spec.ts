// docs/demo.html, the clickable mockup: every page draws in both themes without errors, loads
// nothing from the network, and its main flows work. `pnpm check:release` compares what it says
// with the source (scripts/check-docs.mjs).
import { expect, test } from '@playwright/test';

const DEMO = new URL('../../../docs/demo.html', import.meta.url).href;
let problems: string[];

test.beforeEach(async ({ page }) => {
  problems = [];
  page.on('pageerror', (e) => problems.push(e.message));
  page.on('console', (m) => m.type() === 'error' && problems.push(m.text()));
  page.on('request', (r) => /^https?:/.test(r.url()) && problems.push(`loads ${r.url()}`));
  await page.goto(DEMO);
});
test.afterEach(() => expect(problems).toEqual([]));

test('every page fits in both themes', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const nav = page.locator('#nav a, #nav button');
  await expect(nav).toHaveCount(10);
  for (const theme of ['dark', 'light']) {
    await page.click(`[data-t=${theme}]`);
    for (let i = 0; i < 10; i++) {
      await nav.nth(i).click();
      await expect(page.locator('#content')).not.toBeEmpty();
      const wide = await page
        .locator('.card')
        .evaluateAll((cards) => cards.filter((c) => c.scrollWidth > c.clientWidth + 1).length);
      expect(wide, `cards that overflow, page ${i}, ${theme}`).toBe(0);
      await expect(page.locator('.theme-toggle')).toBeInViewport({ ratio: 1 });
    }
  }
});

test('Claude: find, attach, suggestion, draft kept', async ({ page }) => {
  await page.getByText('Claude Code', { exact: true }).first().click();
  await page.keyboard.press('Control+f');
  await page.fill('#findIn', 'guard');
  await expect(page.locator('#findCount')).toHaveText(/^1\/\d+$/);
  await page.keyboard.press('Escape');
  const file = { mimeType: 'text/plain', buffer: Buffer.from('x') };
  await page.setInputFiles('#cPick', [
    { name: 'notes.txt', ...file },
    { name: '.env', ...file },
  ]);
  await expect(page.locator('#cfiles .att')).toHaveCount(1);
  await page.fill('#cText', 'half a thought');
  await page.getByText('Git Viewer', { exact: true }).first().click();
  await page.getByText('Claude Code', { exact: true }).first().click();
  await expect(page.locator('#cText')).toHaveValue('half a thought');
});

test('tasks: search and start a task in Claude', async ({ page }) => {
  await page.getByText('Tasks', { exact: true }).first().click();
  await page.fill('#taskQ', 'token');
  await expect(page.locator('.kcard')).toHaveCount(1);
  await page.click('.kcard');
  await page.click('#startBtn');
  await expect(page.locator('#title')).toHaveText('Claude Code');
});
