// Find in a Claude session, on the production build, in WebKit (the engine of the app on macOS)
// and Chromium: no letter typed may freeze the page, and only what was searched for is coloured.
//
// Old colours left on the page are only seen in the app's own WebKit; the WebKit of Playwright
// clears them. So the pixels are checked here, and also the cause: a highlight that is replaced
// by a new one, and not emptied and filled again.
// Opt-in with the other budgets: `pnpm perf`.
import { mkdtempSync, realpathSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { E2E_TOKEN } from '../playwright.config';

test.skip(!process.env.DEVHUB_PERF, 'perf budget runs with `pnpm perf`');
test.describe.configure({ timeout: 120_000 });

/** The longest the page may stand still, for anything done in the find box. */
const BLOCK_MS = process.env.CI ? 250 : 100; // CI machines are slower

let dir = '';
test.beforeAll(() => {
  dir = realpathSync(mkdtempSync(join(tmpdir(), 'devhub-find-')));
});

const WORDS =
  'the state error สถานะ หาย หนึ่ง เหลว ให้ ลบแถว function return await config server test'.split(' ');
let seed = 7;
const words = (n: number) =>
  Array.from({ length: n }, () => {
    seed = (seed * 16807) % 2147483647;
    return WORDS[seed % WORDS.length];
  }).join(' ');

/** Rows like a real session: questions, answers with code and tables, long tool outputs. */
const longSession = (rows: number) =>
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

/** One open card with many lines, small enough to check every pixel of it. */
const shortSession = [
  { kind: 'user', id: 'm0', text: 'เริ่ม' },
  {
    kind: 'tool',
    id: 't1',
    name: 'Bash',
    input: { command: 'ลบแถว หนึ่งแถว ลบล้มเหลว ให้ลูกค้าเห็นห้องว่าง' },
    status: 'ok',
    result: Array.from(
      { length: 40 },
      (_, i) => `ทั้ง 5 แถวหาย ไม่มีหน้าต่างให้เห็น state stale stat s ${i}`,
    ).join('\n'),
  },
  { kind: 'assistant', id: 'm2', text: 'ตอบสั้น ๆ' },
];

async function open(page: Page, items: unknown[]) {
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
async function longestBlock(page: Page, act: () => Promise<unknown>, settle = 400) {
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

test('find in a long session never freezes the page', async ({ page }, info) => {
  await open(page, longSession(5000));
  const input = page.getByRole('textbox', { name: 'Find in this session' });
  const got: Record<string, number> = {};
  const measure = async (name: string, act: () => Promise<unknown>) => {
    got[name] = await longestBlock(page, act);
  };
  for (const q of ['s', 'st', 'sta', 'state', 'ห', 'หา', 'หาย', 'e'])
    await measure(`type ${q}`, () => input.fill(q));
  const check = () => {
    for (const [name, ms] of Object.entries(got)) expect(ms, name).toBeLessThan(BLOCK_MS);
  };
  check();
  await expect(page.getByTestId('find-count')).toHaveText(/^\d+\/\d{5,}$/);
  await measure('next', () => input.press('Enter'));
  await measure('previous x20', async () => {
    for (let i = 0; i < 20; i++) await input.press('Shift+Enter');
  });
  await measure('scroll', () =>
    page.evaluate(async () => {
      const m = document.querySelector('.msgs')!;
      for (let i = 0; i < 40; i++) {
        m.scrollTop -= 200;
        await new Promise((r) => setTimeout(r, 8));
      }
    }),
  );
  // To the top of the session and back: the rows between are never all on the page.
  const count = page.getByTestId('find-count');
  await input.fill('rareword');
  await expect(count).toHaveText('2/2');
  await measure('jump to the first row', async () => {
    await input.press('Shift+Enter');
    await expect(count).toHaveText('1/2');
  });
  await expect(page.getByText('a rareword here')).toBeInViewport();
  await measure('type at the top', () => input.fill('state'));
  await measure('show later', () =>
    page.getByRole('button', { name: /^Show later messages/ }).click(),
  );
  await measure('go to the newest', () =>
    page.getByRole('button', { name: 'Go to the newest' }).click(),
  );
  await measure('show earlier', () =>
    page.getByRole('button', { name: /^Show earlier messages/ }).click(),
  );
  expect(await page.locator('.msgs [data-row]').count()).toBeLessThanOrEqual(400);
  await measure('no match', () => input.fill('zzqq'));
  await measure('close', () => input.press('Escape'));
  console.log(`find, longest block in ms (${info.project.name}):`, JSON.stringify(got));
  check();
});

/** Coloured pixels away from every match on the screen, and matches with no colour. */
async function wrongPaint(page: Page, query: string) {
  await page.waitForTimeout(350);
  const spots = await page.evaluate((q) => {
    const box = document.querySelector('.msgs')!;
    const view = box.getBoundingClientRect();
    const bar = document.querySelector('.find-bar')?.getBoundingClientRect();
    const out: number[][] = [];
    const walk = document.createTreeWalker(box, NodeFilter.SHOW_TEXT);
    while (q && walk.nextNode()) {
      const n = walk.currentNode as Text;
      const el = n.parentElement!;
      const card = el.closest('details');
      if (el.closest('.who') || (card && !card.open && !el.closest('summary'))) continue;
      for (let i = n.data.indexOf(q); i >= 0; i = n.data.indexOf(q, i + 1)) {
        const r = document.createRange();
        r.setStart(n, i);
        r.setEnd(n, i + q.length);
        for (const c of r.getClientRects()) {
          let [l, t, right, b] = [c.left, c.top, c.right, c.bottom];
          for (let e: Element | null = el; e && e !== document.body; e = e.parentElement) {
            const s = getComputedStyle(e);
            if (s.overflowX === 'visible' && s.overflowY === 'visible') continue;
            const v = e.getBoundingClientRect();
            [l, t] = [Math.max(l, v.left), Math.max(t, v.top)];
            [right, b] = [Math.min(right, v.right), Math.min(b, v.bottom)];
          }
          if (right - l > 1 && b - t > 1) out.push([l, t, right, b]);
        }
      }
    }
    const rect = (r?: DOMRect) => (r ? [r.left, r.top, r.right, r.bottom] : [0, 0, 0, 0]);
    return { matches: out, view: rect(view), bar: rect(bar), width: innerWidth };
  }, query);
  const png = (await page.screenshot({ animations: 'disabled' })).toString('base64');
  // Decoded in a blank page: the app's CSP has no reason to allow this.
  const blank = await page.context().newPage();
  const result = await blank.evaluate(
    async ({ png, spots }) => {
      const img = new Image();
      img.src = `data:image/png;base64,${png}`;
      await img.decode();
      const c = new OffscreenCanvas(img.width, img.height).getContext('2d')!;
      c.drawImage(img, 0, 0);
      const { data } = c.getImageData(0, 0, img.width, img.height);
      const k = img.width / spots.width;
      const inside = (x: number, y: number, r: number[], gx = 0, gy = 0) =>
        x >= r[0]! - gx && x < r[2]! + gx && y >= r[1]! - gy && y < r[3]! + gy;
      const near = (i: number, rgb: number[]) =>
        rgb.every((v, j) => Math.abs(data[i + j]! - v) < 26);
      let stale = 0;
      const seen = spots.matches.map(() => 0);
      for (let py = 0; py < img.height; py++)
        for (let px = 0; px < img.width; px++) {
          const [x, y, i] = [px / k, py / k, (py * img.width + px) * 4];
          if (!inside(x, y, spots.view) || inside(x, y, spots.bar, 14, 14)) continue;
          if (!near(i, [255, 229, 138]) && !near(i, [255, 150, 50])) continue;
          // Accents and line height reach a little outside the box of the text.
          if (!spots.matches.some((r) => inside(x, y, r, 4, 9))) stale++;
          spots.matches.forEach((r, j) => (seen[j]! += inside(x, y, r) ? 1 : 0));
        }
      const bare = spots.matches.filter((r, j) => {
        const covered = r[1]! < spots.bar[3]! + 14 && r[2]! > spots.bar[0]! - 14;
        return !covered && seen[j]! < (r[2]! - r[0]!) * (r[3]! - r[1]!) * k * k * 0.3;
      });
      return { stale, bare: bare.length, matches: spots.matches.length };
    },
    { png, spots },
  );
  await blank.close();
  return result;
}

test('only the text searched for is coloured', async ({ page }) => {
  await open(page, shortSession);
  await page.locator('.msgs details').evaluate((d: HTMLDetailsElement) => (d.open = true));
  const input = page.getByRole('textbox', { name: 'Find in this session' });
  const check = async (q: string, step: string) => {
    const r = await wrongPaint(page, q);
    expect.soft(r.stale, `old colour left: ${step}`).toBeLessThan(12);
    expect.soft(r.bare, `match without colour: ${step}`).toBe(0);
    return r;
  };
  const same = () =>
    page.evaluate(() => {
      const w = window as unknown as { __marks?: unknown[] };
      const now = ['chat-find', 'chat-find-current'].map((k) => CSS.highlights.get(k));
      const before = (w.__marks ??= now);
      return now.every((h, i) => h && h === before[i]);
    });
  // Letter by letter, back again, and to text that is not there.
  for (const q of ['ห', 'หา', 'หาย', 'หา', 's', 'st', 'sta', 'stale', 'stalezz', 'แถว']) {
    await input.fill(q);
    await check(q, q);
    expect.soft(await same(), `the same highlights: ${q}`).toBe(true);
  }
  for (let i = 0; i < 3; i++) await input.press('Enter');
  expect((await check('แถว', 'next')).matches).toBeGreaterThan(3);
  await page
    .locator('.msgs pre')
    .last()
    .evaluate((p) => (p.scrollTop += 130));
  await check('แถว', 'scrolled');
  await input.fill('');
  await check('', 'emptied');
  await input.fill('ห');
  await page.waitForTimeout(300);
  await input.press('Escape');
  await check('', 'closed');
});
