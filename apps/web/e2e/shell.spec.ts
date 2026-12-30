import { expect, test, type Page } from '@playwright/test';
import { PAGES } from '@devhub/shared';
import { E2E_TOKEN } from '../playwright.config';

const mod = process.platform === 'darwin' ? 'Meta' : 'Control';

async function openApp(page: Page, path = '/') {
  await page.goto(`${path}#token=${E2E_TOKEN}`);
  await expect(page.getByTestId('server-status')).toHaveAttribute('data-status', 'online');
}

test('nothing opens by itself on a fresh start', async ({ page }) => {
  await openApp(page);
  await expect(page.getByTestId('page-home')).toBeVisible();
  await page.waitForLoadState('networkidle');
  await expect(page.getByRole('dialog')).toHaveCount(0);
});

test('a very long session title is cut, Home never scrolls sideways', async ({ page }) => {
  await page.route(/\/claude\/projects$/, (r) =>
    r.fulfill({
      json: [
        {
          id: 1,
          name: 'acme',
          path: '/tmp/acme',
          addedAt: '2026-12-01',
          untrusted: [],
          rules: false,
        },
      ],
    }),
  );
  await page.route(/\/claude\/projects\/1\/sessions$/, (r) =>
    r.fulfill({
      json: [
        {
          id: 'a',
          title: 'ข้อความยาวมาก long title '.repeat(20),
          lastModified: Date.now(),
          customTitle: false,
        },
      ],
    }),
  );
  await openApp(page);
  const row = page.locator('.task-row', { hasText: 'long title' });
  await expect(row).toBeVisible();
  const wide = await row.evaluate((e) => {
    const over: string[] = [];
    for (let p = e.parentElement; p; p = p.parentElement)
      if (p.scrollWidth > p.clientWidth + 1) over.push(p.className || p.tagName);
    return over;
  });
  expect(wide).toEqual([]);
});

test('opens the shell and strips the token from the URL', async ({ page }) => {
  await openApp(page);
  expect(page.url()).not.toContain('token=');
  await expect(page.locator('.brand')).toContainText('DevHub');
  await expect(page.getByTestId('app-version')).toHaveText(/^v\d+\.\d+\.\d+ · local$/);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');
});

test('every page route exists and is reachable from the sidebar', async ({ page }) => {
  await openApp(page);
  for (const p of PAGES) {
    await page.getByTestId(`nav-${p.id}`).click();
    await expect(page).toHaveURL(new RegExp(`${p.path === '/' ? '/$' : p.path + '$'}`));
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(p.name);
    await expect(page.getByTestId(`page-${p.id}`)).toBeVisible();
  }
});

test('deep links load directly', async ({ page }) => {
  await openApp(page, '/git');
  await expect(page.getByTestId('page-git')).toBeVisible();
});

test('Cmd/Ctrl+K palette navigates', async ({ page }) => {
  await openApp(page);
  await page.keyboard.press(`${mod}+k`);
  const input = page.getByPlaceholder('Type a page, task, request or command…');
  await expect(input).toBeFocused();
  await input.fill('git');
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(/\/git$/);
  await expect(input).toBeHidden();

  await page.keyboard.press(`${mod}+k`);
  await input.fill('zzzz-nothing');
  await expect(page.getByText('No results')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(input).toBeHidden();
});

test('G then a letter jumps to a page', async ({ page }) => {
  await openApp(page);
  await page.keyboard.press('g');
  await page.keyboard.press('a');
  await expect(page).toHaveURL(/\/collections$/);
});

test('theme toggle switches and persists', async ({ page }) => {
  await openApp(page);
  await page.getByRole('radio', { name: 'Light' }).click();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  await page.reload();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  await page.getByRole('radio', { name: 'Dark' }).click();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
});

test('theme can follow the system appearance, live', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'light' });
  await openApp(page);
  await page.getByRole('radio', { name: 'System' }).click();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  await page.emulateMedia({ colorScheme: 'dark' });
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await page.reload();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await expect(page.getByRole('radio', { name: 'System' })).toHaveAttribute('aria-checked', 'true');
  await page.getByRole('radio', { name: 'Dark' }).click();
});

test('the language switch toggles English and Thai', async ({ page }) => {
  await openApp(page);
  const nav = page.getByRole('navigation');
  const crumb = page.locator('.topbar .crumb');
  await expect(crumb).toHaveText('· Today at a glance');
  await expect(nav.getByText('Tools', { exact: true })).toBeVisible();
  const sw = page.getByTestId('lang-switch');
  await sw.getByRole('button', { name: 'ไทย' }).click();
  await expect(crumb).toHaveText('· ภาพรวมวันนี้');
  await expect(nav.getByText('เครื่องมือ', { exact: true })).toBeVisible();
  // Leave the app in English: the language is saved in the core and other specs expect it.
  await sw.getByRole('button', { name: 'EN' }).click();
  await expect(crumb).toHaveText('· Today at a glance');
  await expect(sw.getByRole('button', { name: 'EN' })).toHaveAttribute('aria-pressed', 'true');
});

test('without a session token the API is refused and the UI says so', async ({ page, request }) => {
  const res = await request.get('/api/health');
  expect(res.status()).toBe(401);
  await page.goto('/');
  await expect(page.getByTestId('no-session')).toBeVisible();
});

test('? lists the keyboard shortcuts', async ({ page }) => {
  await page.goto(`/#token=${E2E_TOKEN}`);
  await expect(page.getByTestId('page-home')).toBeVisible();
  await page.keyboard.press('?');
  const dlg = page.getByTestId('shortcuts');
  await expect(dlg).toBeVisible();
  await expect(dlg).toContainText('Git Viewer');
  await page.keyboard.press('Escape');
  await expect(dlg).toBeHidden();
});
