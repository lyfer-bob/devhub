// A long Claude session in the page, and how long the page stands still. For the perf specs.
import { mkdtempSync, realpathSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { expect, type Page } from '@playwright/test';
import { E2E_TOKEN } from '../playwright.config';

/** The longest the page may stand still, for anything done in the chat. */
export const BLOCK_MS = process.env.CI ? 250 : 100; // CI machines are slower

let dir = '';

const WORDS =
  'the state error สถานะ หาย หนึ่ง เหลว ให้ ลบแถว function return await config server test'.split(' ');
let seed = 7;
const words = (n: number) =>
  Array.from({ length: n }, () => {
    seed = (seed * 16807) % 2147483647;
    return WORDS[seed % WORDS.length];
  }).join(' ');

/** Rows like a real session: questions, answers with code and tables, long tool outputs. */
export const longSession = (rows: number) =>
  Array.from({ length: rows }, (_, i) => {
    if (i === 0 || i === rows - 5) return { kind: 'user', id: `m${i}`, text: 'a rareword here' };
    if (i % 5 === 0) return { kind: 'user', id: `m${i}`, text: words(30) };
    if (i % 5 === 1)
      return {
        kind: 'assistant',
        id: `m${i}`,
        text: `## ${words(4)}\n\n- **${words(2)}** ${words(12)}\n\n\`\`\`ts\n${words(8)}\n${words(8)}\n\`\`\`\n\n| a | b |\n|---|---|\n| ${words(2)} | ${words(3)} |`,
      };
    return {
      kind: 'tool',
      id: `t${i}`,
      name: 'Bash',
      input: { command: words(8) },
      status: 'ok',
      result: Array.from({ length: 60 }, () => words(9)).join('\n'),
    };
  });

export async function open(page: Page, items: unknown[]) {
  dir ||= realpathSync(mkdtempSync(join(tmpdir(), 'devhub-chat-')));
  await page.route(/\/claude\/projects\/\d+\/sessions$/, (r) =>
    r.fulfill({ json: [{ id: 's', title: 'The session', lastModified: 1, customTitle: false }] }),
  );
  await page.route(/\/claude\/projects\/\d+\/sessions\/[^/]+$/, (r) =>
    r.fulfill({
      json: {
        items,
        usage: { inputTokens: 0, outputTokens: 0, cacheReadTokens: 0, costUsd: null },
      },
    }),
  );
  await page.goto(`/claude#token=${E2E_TOKEN}`);
  const wiz = page.getByTestId('wizard');
  await wiz.waitFor({ timeout: 3000 }).catch(() => {});
  if (await wiz.isVisible()) await page.keyboard.press('Escape');
  const proj = page.getByRole('button', { name: basename(dir), exact: true });
  const row = page.getByRole('listitem').filter({ hasText: 'The session' });
  await expect(page.getByRole('button', { name: '+ Add' })).toBeVisible();
  if (await proj.isVisible().catch(() => false)) {
    if (!(await row.isVisible())) await proj.click();
  } else {
    await page.getByRole('button', { name: '+ Add' }).click();
    await page.getByLabel('Project folder path').fill(dir);
    await page.getByLabel('Project folder path').press('Enter');
  }
  await row.click();
  await expect(page.locator('.msgs > *').nth(1)).toBeAttached();
  await page.getByLabel('Message to Claude').focus();
  await page.keyboard.press('ControlOrMeta+f');
  await expect(page.getByTestId('find-bar')).toBeVisible();
}

/** Does it and returns the longest time the page could not answer, painting included. */
export async function longestBlock(page: Page, act: () => Promise<unknown>, settle = 400) {
  await page.evaluate(() => {
    const w = window as unknown as { __gap: number; __tick: ReturnType<typeof setTimeout> };
    clearTimeout(w.__tick);
    w.__gap = 0;
    let last = performance.now();
    const tick = () => {
      const now = performance.now();
      w.__gap = Math.max(w.__gap, now - last);
      last = now;
      w.__tick = setTimeout(tick, 4);
    };
    tick();
  });
  await act();
  await page.waitForTimeout(settle);
  return page.evaluate(() => Math.round((window as unknown as { __gap: number }).__gap));
}
