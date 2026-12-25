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

test('the person filter changes every page, or only one', async ({ page }) => {
  const pick = async (name: string, only = false) => {
    await page.click('#personBtn');
    if (only) await page.click('#personMenu [data-h="1"]');
    await page.locator('.person-row', { hasText: name }).click();
  };
  await page.locator('#nav [data-p=tasks]').click();
  await expect(page.locator('.kcard')).toHaveCount(8);
  await pick('Sam');
  await expect(page.locator('.kcard')).toHaveCount(2);
  await page.locator('#nav [data-p=dash]').click();
  await expect(page.locator('#dashArea')).toContainText('DEV-152');
  await expect(page.locator('#dashArea')).not.toContainText('DEV-142');
  await page.click('#dashTab [data-v=pts]');
  await expect(page.locator('.pts-summary')).toContainText('Sprint 24 · Sam (total 8 points)');
  await pick('Kim', true);
  await expect(page.locator('#personBtn')).toContainText('this page');
  await expect(page.locator('.pts-summary')).toContainText('· Kim (total 6 points)');
  await page.locator('#nav [data-p=home]').click();
  await expect(page.locator('#personBtn')).toContainText('Sam');
  await pick('Everyone');
  await page.locator('#nav [data-p=dash]').click();
  await page.click('#dashTab [data-v=pts]');
  await expect(page.locator('#dashArea')).toContainText("Everyone's tasks share");
  await page.locator('#nav [data-p=git]').click();
  await expect(page.locator('#personBtn')).toHaveCount(0);
});

test("a task in the lead's status is read-only", async ({ page }) => {
  await page.getByText('Tasks', { exact: true }).first().click();
  const col = page.locator('.col[data-s=done] .kcard').first();
  await expect(col).toHaveAttribute('draggable', 'false');
  await col.click();
  await expect(page.locator('.drawer')).toContainText('Only your lead changes tasks');
  await expect(page.locator('.drawer #startBtn, .drawer input')).toHaveCount(0);
  await page.keyboard.press('Escape');
  await page.locator('.col[data-s=prog] .kcard').first().click();
  await expect(page.locator('#startBtn')).toBeVisible();
});

test('Git: clone from a URL; Claude: a new folder asks for trust', async ({ page }) => {
  await page.getByText('Git Viewer', { exact: true }).first().click();
  await page.getByLabel('Choose repo').selectOption('add');
  await page.click('#addFrom button:last-child');
  await page.fill('#cloneUrl', 'https://github.com/acme/portal.git');
  await page.click('#cloneGo');
  await expect(page.locator('#cloneRun')).toContainText('Cloning portal');
  await expect(page.locator('#cloneRun')).toBeHidden();

  await page.getByText('Claude Code', { exact: true }).first().click();
  await page.click('#newProj');
  await expect(page.locator('#cText')).toBeHidden();
  await page.click('#trustYes');
  await expect(page.locator('#cText')).toBeVisible();
});
