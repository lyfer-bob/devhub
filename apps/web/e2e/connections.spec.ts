import { expect, test } from '@playwright/test';
import { E2E_TOKEN } from '../playwright.config';

test.describe.configure({ mode: 'serial' });

test('Setup wizard walks the 5 services', async ({ page }) => {
  await page.goto(`/connections#token=${E2E_TOKEN}`);
  await expect(page.getByTestId('server-status')).toHaveAttribute('data-status', 'online');
  await expect(page.getByTestId('conn-notion')).toBeVisible();
  const wiz = page.getByTestId('wizard');
  await page.getByRole('button', { name: 'Open setup wizard' }).click();
  await expect(wiz).toBeVisible();
  for (const name of ['Notion', 'Google Calendar & Meet', 'GitHub', 'Claude', 'Telegram Bot']) {
    await expect(wiz.getByRole('heading', { level: 3 })).toHaveText(`Connect ${name}`);
    await wiz.getByRole('button', { name: /^(Next|Finish)$/ }).click();
  }
  await expect(wiz).toBeHidden();
});

test('Notion token round-trips through the keychain and shows only a mask', async ({ page }) => {
  await page.goto(`/connections#token=${E2E_TOKEN}`);
  const card = page.getByTestId('conn-notion');
  await expect(card).toHaveAttribute('data-state', 'off');
  const secret = `ntn_e2e_${Date.now()}_wxyz`;
  await card.getByLabel('Notion token').fill(secret);
  await card.getByRole('button', { name: 'Connect Notion' }).click();
  await expect(card).toHaveAttribute('data-state', 'on');
  await expect(card).toContainText('••••wxyz');
  await expect(page.locator('body')).not.toContainText(secret);
  await expect(page.getByTestId('nav-connections')).toContainText('/5');

  // Survives a reload (state comes from the server + keychain).
  await page.reload();
  await expect(page.getByTestId('conn-notion')).toHaveAttribute('data-state', 'on');

  // A token Notion does not know: the Test button says so.
  await page.getByTestId('conn-notion').getByRole('button', { name: 'Test', exact: true }).click();
  await expect(page.getByText(/^Notion: test failed · /)).toBeVisible();

  await page.getByTestId('conn-notion').getByRole('button', { name: 'Disconnect' }).click();
  await expect(page.getByTestId('conn-notion')).toHaveAttribute('data-state', 'off');
});

test('Telegram token stays pending until pairing', async ({ page }) => {
  await page.goto(`/connections#token=${E2E_TOKEN}`);
  const card = page.getByTestId('conn-telegram');
  await card.getByLabel('Telegram Bot token').fill('123456789:AAe2e-test-token');
  await card.getByRole('button', { name: 'Connect bot' }).click();
  await expect(card).toHaveAttribute('data-state', 'pending');
  await card.getByRole('button', { name: 'Disconnect' }).click();
  await expect(card).toHaveAttribute('data-state', 'off');
});

test('Claude Code: version, update now and the auto-update switch', async ({ page }) => {
  await page.goto(`/connections#token=${E2E_TOKEN}`);
  const box = page.getByTestId('conn-claude').getByTestId('claude-update');
  await expect(box).toContainText('Claude Code 2.1.400');
  await box.getByRole('button', { name: 'Update now' }).click();
  await expect(box).toHaveAttribute('data-state', 'current');
  await expect(box).toContainText('Up to date');
  const auto = box.getByRole('checkbox', { name: /Update by itself/ });
  await expect(auto).toBeChecked();
  await auto.click();
  await expect(auto).not.toBeChecked();
  await page.reload();
  await expect(auto).not.toBeChecked();
  await auto.click();
  await expect(auto).toBeChecked();
});
