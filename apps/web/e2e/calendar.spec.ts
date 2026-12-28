import { expect, test, type BrowserContext, type Page } from '@playwright/test';
import { E2E_TOKEN } from '../playwright.config';

// Runs against the fake Google OAuth + Calendar API (DEVHUB_GOOGLE_FAKE=1): the consent screen
// is skipped and the auth URL goes straight to DevHub's loopback callback.
test.describe.configure({ mode: 'serial' });

/** Never load real Meet / Calendar pages from tests. */
async function stubExternal(context: BrowserContext) {
  await context.route(/^https:\/\/(meet|calendar|docs)\.google\.com\//, (r) =>
    r.fulfill({ contentType: 'text/html', body: '<title>external</title>' }),
  );
}

/** The E2E keychain outlives a run: leave no Google token behind. */
async function disconnectGoogle(page: Page) {
  await page.goto(`/connections#token=${E2E_TOKEN}`);
  const card = page.getByTestId('conn-google');
  await expect(card).toHaveAttribute('data-state', /on|off/);
  if ((await card.getAttribute('data-state')) === 'on') {
    await card.getByRole('button', { name: 'Disconnect' }).click();
    await expect(card).toHaveAttribute('data-state', 'off');
  }
}

test.afterAll(async ({ browser }) => {
  const page = await browser.newPage();
  await disconnectGoogle(page);
  await page.close();
});

test('sign in with Google through the loopback callback', async ({ page, context }) => {
  await disconnectGoogle(page);
  await page.goto('/');
  await expect(page.getByTestId('stat-next-meeting')).toContainText('Google not connected');

  await page.goto('/connections');
  const card = page.getByTestId('conn-google');
  const popupP = context.waitForEvent('page');
  await card.getByRole('button', { name: 'Sign in with Google' }).click();
  const popup = await popupP;
  await expect(popup.locator('body')).toContainText('Google connected');
  expect(new URL(popup.url()).hostname).toBe('127.0.0.1');
  await popup.close();

  await expect(card).toHaveAttribute('data-state', 'on');
  await expect(card).toContainText('dev@example.com');
  // "Design sync" is always ~40 min ahead, but the fixed 14:00 "Sprint review" comes first
  // between about 13:20 and 14:00, and the fixed 16:00 "1:1" from about 15:20 to 16:30.
  await expect(page.getByTestId('next-meeting')).toContainText(
    /Design sync|Sprint review|1:1 with team lead/,
  );
});

test('calendar day / week / list and event details', async ({ page, context }) => {
  await stubExternal(context);
  await page.goto(`/calendar#token=${E2E_TOKEN}`);
  await expect(page.getByTestId('next-card')).toContainText(
    /Design sync|Sprint review|1:1 with team lead/,
  );

  const review = page.getByTestId('cal-event').filter({ hasText: 'Sprint review' });
  await review.click();
  const detail = page.getByTestId('event-detail');
  await expect(detail).toContainText('8 guests');
  await expect(detail).toContainText('• demo');
  await expect(detail).not.toContainText('<script>');
  await expect(detail).toContainText('Sprint 24 notes');

  const popupP = context.waitForEvent('page');
  await detail.getByRole('button', { name: /Join Google Meet/ }).click();
  const meet = await popupP;
  await meet.waitForLoadState();
  expect(meet.url()).toBe('https://meet.google.com/xyz-uvwx-rst');
  await meet.close();

  // Declined meetings are drawn but never become "next".
  await expect(
    page.getByTestId('cal-event').filter({ hasText: 'Optional brown bag' }),
  ).toBeVisible();

  await page.getByRole('radio', { name: 'Week' }).click();
  await expect(page.getByTestId('cal-event').filter({ hasText: 'Sprint planning' })).toBeVisible();
  await page.getByRole('radio', { name: 'List' }).click();
  await expect(page.getByTestId('cal-list')).toContainText('Sprint planning');
  await expect(page.getByTestId('cal-list')).toContainText('Company outing'); // event title in the fake calendar
});

test('calendar month view: navigate months, open a day', async ({ page }) => {
  await page.goto(`/calendar#token=${E2E_TOKEN}`);
  await page.getByRole('radio', { name: 'Month' }).click();
  const month = page.getByTestId('cal-month');
  const today = month.locator('.mo-cell.today');
  await expect(today).toHaveCount(1);
  await expect(today).toContainText('Daily standup');
  await expect(today.locator('.mo-more')).toContainText('more'); // capped at 3 per day
  const title = await page.getByTestId('cal-title').textContent();

  await page.getByRole('button', { name: 'Next', exact: true }).click();
  await expect(page.getByTestId('cal-title')).not.toHaveText(title!);
  // Next month's grid can start with the last days of this one; the month after never does.
  await page.getByRole('button', { name: 'Next', exact: true }).click();
  await expect(month.locator('.mo-cell.today')).toHaveCount(0);
  await page.getByRole('button', { name: 'Today' }).click();
  await expect(page.getByTestId('cal-title')).toHaveText(title!);

  await today.locator('.mo-num').click();
  await expect(page.getByRole('radio', { name: 'Day', exact: true })).toBeChecked();
  // The fake puts "Design sync" ~40 minutes from now: late in the evening that is tomorrow.
  const soon = new Date(Date.now() + 45 * 60_000);
  if (soon.getDate() !== new Date().getDate()) {
    await page.getByRole('button', { name: 'Next', exact: true }).click();
  }
  await expect(page.getByTestId('cal-event').filter({ hasText: 'Design sync' })).toBeVisible();
});

test('home shows the next meeting and today', async ({ page }) => {
  await page.goto(`/#token=${E2E_TOKEN}`);
  await expect(page.getByTestId('stat-next-meeting')).toContainText(
    /Design sync|Sprint review|1:1 with team lead/,
  );
  await expect(page.getByTestId('today-timeline')).toContainText('Daily standup');
  await expect(page.getByTestId('today-timeline')).not.toContainText('Optional brown bag');
});
