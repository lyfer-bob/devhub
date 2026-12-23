import { execFileSync } from 'node:child_process';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { makeFixtureRepo } from '../../../scripts/make-fixture-repo.mjs';
import { E2E_TOKEN } from '../playwright.config';

// DEVHUB_GITHUB_FAKE: a logged-in gh (octo-dev) and PRs #12 (feature/login, CI failing) and
// #9 (fix/typo, merged) on whatever GitHub repo the origin points to.

test('sign in with the gh login, then branches show PR and CI status', async ({ page }) => {
  const root = join(mkdtempSync(join(tmpdir(), 'devhub-e2e-gh-')), 'fx');
  const { repo } = makeFixtureRepo(root);
  const git = (...args: string[]) =>
    execFileSync('git', args, {
      cwd: repo,
      env: { PATH: process.env.PATH, HOME: root, GIT_CONFIG_NOSYSTEM: '1' },
    });
  git('remote', 'set-url', 'origin', 'git@github.com:acme/app.git');
  git('branch', 'feature/login');

  await page.goto(`/connections#token=${E2E_TOKEN}`);
  const card = page.getByTestId('conn-github');
  await expect(card).toHaveAttribute('data-state', 'off');
  await card.getByTestId('github-connect').click();
  await expect(card).toHaveAttribute('data-state', 'on');
  await expect(card).toContainText('octo-dev');
  await expect(page.locator('body')).not.toContainText('gho_');
  // The Test button calls the service and says what it answered.
  await card.getByRole('button', { name: 'Test', exact: true }).click();
  await expect(
    page.getByText(/^GitHub: connection OK · octo-dev · replied in \d+ ms$/),
  ).toBeVisible();

  await page.goto(`/git#token=${E2E_TOKEN}`);
  const picker = page.getByLabel('Choose repo');
  const field = page.getByLabel('Repo path');
  await expect(picker.or(field)).toBeVisible();
  if (await picker.isVisible()) await picker.selectOption('add');
  await field.fill(repo);
  await field.press('Enter');
  await expect(field).toBeHidden();

  const badge = page.getByTestId('ref-feature/login').getByTestId('pr-12');
  await expect(badge).toBeVisible();
  await expect(badge).toContainText('#12');
  await expect(badge.locator('.ci.bad')).toHaveText('✗');
  await expect(badge).toHaveAttribute('title', /Login page.*CI failed/);

  // Disconnect again so other specs start from "off".
  await page.goto(`/connections#token=${E2E_TOKEN}`);
  await page.getByTestId('conn-github').getByRole('button', { name: 'Disconnect' }).click();
  await expect(page.getByTestId('conn-github')).toHaveAttribute('data-state', 'off');
});
