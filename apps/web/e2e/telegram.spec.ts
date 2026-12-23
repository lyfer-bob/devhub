import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import { E2E_TOKEN } from '../playwright.config';

test.describe.configure({ mode: 'serial' });

// The server runs with DEVHUB_FAKES=1: an in-memory Bot API. These helpers play the
// phone side through test-only routes.
const FAKE_TOKEN = '123456789:AAFakeTokenForDevHubTestsOnly0000000';
const headers = { 'x-devhub-token': E2E_TOKEN, 'content-type': 'application/json' };
const say = (request: APIRequestContext, text: string, from: 'owner' | 'stranger' = 'owner') =>
  request.post('/api/telegram/fake/say', { headers, data: { text, from } });

async function open(page: Page, path: string) {
  await page.goto(`${path}#token=${E2E_TOKEN}`);
}

test('connect the bot, pair with the code, then use it from the phone', async ({
  page,
  request,
}) => {
  await open(page, '/connections');
  const card = page.getByTestId('conn-telegram');
  await card.getByLabel('Telegram Bot token').fill(FAKE_TOKEN);
  await card.getByRole('button', { name: 'Connect bot' }).click();
  await expect(card).toHaveAttribute('data-state', 'pending');
  await expect(card).toContainText('@devhub_fake_bot');
  const code = (await card.getByTestId('tg-code').innerText()).replace(/\s/g, '');
  expect(code).toMatch(/^\d{6}$/);

  // A stranger guessing does not pair.
  await say(request, '000000' === code ? '111111' : '000000', 'stranger');
  await say(request, code.replace(/^(\d{3})/, '$1 '));
  await expect(card).toHaveAttribute('data-state', 'on');
  await expect(card).toContainText('Alex');

  await open(page, '/telegram');
  const conn = page.getByTestId('tg-connection');
  await expect(conn).toContainText('Online');
  await expect(page.getByTestId('tg-paired')).toHaveText('Alex (ID ••••4821)');

  await say(request, '/help');
  await say(request, '/today', 'stranger');
  const log = page.getByTestId('tg-log');
  await expect(log.getByText('/help', { exact: true })).toBeVisible();
  await expect(log.locator('.task-row', { hasText: '/today' })).toContainText('Ignored');
  await expect(log.locator('.task-row', { hasText: '(pairing code)' }).first()).toContainText(
    'Done',
  );
  // The phone view shows the conversation, never the stranger.
  await expect(page.locator('.phone .tg-me', { hasText: '/help' })).toBeVisible();
  await expect(page.locator('.phone .tg-me', { hasText: '/today' })).toHaveCount(0);

  // The bot's replies went only to the paired user.
  const sent = (await (await request.get('/api/telegram/fake/sent', { headers })).json()) as {
    text: string;
  }[];
  expect(sent.some((m) => m.text.startsWith('DevHub commands'))).toBe(true);
});

test('kill switch turns the bot off and on', async ({ page, request }) => {
  await open(page, '/telegram');
  const conn = page.getByTestId('tg-connection');
  await conn.getByRole('button', { name: 'Turn the bot off now' }).click();
  await expect(conn).toContainText('Off (kill switch)');
  await conn.getByRole('button', { name: 'Turn the bot on' }).click();
  await expect(conn).toContainText('Online');

  await conn.getByRole('button', { name: 'Unpair' }).click();
  await expect(conn.getByTestId('tg-code')).toBeVisible();

  // Leave the keychain clean.
  const res = await request.delete('/api/connections/telegram', { headers });
  expect(res.ok()).toBe(true);
  await expect(page.getByText('No Telegram bot connected yet')).toBeVisible();
});
