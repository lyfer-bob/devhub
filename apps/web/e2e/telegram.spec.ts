import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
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

type Msg = {
  text: string;
  messageId: number;
  keyboard: { text: string; callback_data: string }[][] | null;
};

test('phone: type, tap the session, answer questions by tapping; the app shows the same session', async ({
  page,
  request,
}) => {
  const dir = mkdtempSync(join(tmpdir(), 'devhub-tg-'));
  const added = await request.post('/api/claude/projects', { headers, data: { path: dir } });
  const project = (await added.json()) as { id: number; name: string };
  const sent = async () =>
    (await (await request.get('/api/telegram/fake/sent', { headers })).json()) as Msg[];
  /** Waits for the newest message with this text, then taps one of its buttons. */
  const tap = async (part: string, button: string) => {
    let data = '';
    let messageId = 0;
    await expect
      .poll(async () => {
        const m = (await sent()).findLast((x) => x.text.includes(part));
        const b = m?.keyboard?.flat().find((x) => x.text.includes(button));
        data = b?.callback_data ?? '';
        messageId = m?.messageId ?? 0;
        return data;
      })
      .not.toBe('');
    await request.post('/api/telegram/fake/tap', { headers, data: { data, messageId } });
  };
  await say(request, '/new');
  // With one project /new needs no choice; other tests may have left more.
  await expect.poll(async () => (await sent()).at(-1)?.text).toMatch(/in which project|Just type/);
  if ((await sent()).at(-1)!.text.includes('in which project'))
    await tap('in which project', project.name);
  await expect.poll(async () => (await sent()).at(-1)?.text).toContain('Just type');
  await say(request, 'ask many');
  await tap('Question 1 of 2', 'next-major');
  await tap('Question 2 of 2', 'Unit');
  await tap('✅ A. Unit', 'Next');
  await tap('Send these answers?', 'Send answer');
  await expect
    .poll(async () => (await sent()).some((m) => m.text.startsWith('✅ Done')))
    .toBe(true);

  await open(page, '/telegram');
  await expect(page.getByTestId('tg-log')).toContainText('answered: next-major · Unit');
  // It is an ordinary session of the app, in Auto mode.
  const runs = (await (await request.get('/api/claude/runs', { headers })).json()) as {
    projectId: number;
    mode: string;
  }[];
  expect(runs.find((r) => r.projectId === project.id)?.mode).toBe('auto');
  await request.delete(`/api/claude/projects/${project.id}`, { headers });
});

test('the sprint summary is off at first; the switch and the time are kept', async ({ page }) => {
  await open(page, '/telegram');
  const card = page.getByTestId('tg-summary');
  const on = card.getByRole('checkbox');
  await expect(on).not.toBeChecked();
  await expect(card.getByLabel('Time')).toHaveValue('17:00');
  await on.click();
  await expect(on).toBeChecked();
  await card.getByLabel('Time').fill('16:30');
  const saved = page.waitForResponse((r) => r.url().endsWith('/telegram/summary') && r.ok());
  await card.getByLabel('Time').blur();
  await saved;
  await page.reload();
  await expect(card.getByLabel('Time')).toHaveValue('16:30');
  await expect(on).toBeChecked();
  await on.click();
  await expect(on).not.toBeChecked();
});

test('the daily report: switch, time and language are kept', async ({ page }) => {
  await open(page, '/telegram');
  const card = page.getByTestId('tg-daily');
  const on = card.getByRole('checkbox');
  await expect(on).not.toBeChecked();
  await on.click();
  await expect(on).toBeChecked();
  const lang = card.getByLabel('Language of the report');
  const saved = page.waitForResponse((r) => r.url().endsWith('/telegram/daily') && r.ok());
  await lang.selectOption('th');
  await saved;
  // Work hours: kept, and never the wrong way round.
  const ends = card.getByLabel('Work ends at');
  await expect(card.getByLabel('Work starts at')).toHaveValue('08:30');
  await expect(ends).toHaveValue('17:00');
  await ends.fill('08:00');
  await ends.blur();
  await expect(page.getByText('Work must start before it ends')).toBeVisible();
  await expect(ends).toHaveValue('17:00');
  const good = page.waitForResponse((r) => r.url().endsWith('/telegram/daily') && r.ok());
  await ends.fill('18:00');
  await ends.blur();
  await good;
  await expect(card).toContainText('It goes out before work ends');
  await page.reload();
  await expect(ends).toHaveValue('18:00');
  await expect(lang).toHaveValue('th');
  await expect(on).toBeChecked();
  await on.click();
  await expect(on).not.toBeChecked();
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
