// Performance budgets (CLAUDE.md): page switch < 100 ms, Cmd+K < 50 ms; Git Viewer with 50k
// commits → first rows < 300 ms (once DevHub has written the commit-graph) and 60 fps
// scrolling; a 200-file commit opens without freezing.
// Opt-in because building the repo takes ~10 s: `pnpm perf` (sets DEVHUB_PERF=1).
// Set DEVHUB_PERF_REPO to reuse an existing repo made by scripts/make-perf-repo.mjs.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { PAGES } from '@devhub/shared';
import { expect, test, type Page } from '@playwright/test';
import { makePerfRepo } from '../../../scripts/make-perf-repo.mjs';
import { E2E_TOKEN } from '../playwright.config';

test.skip(!process.env.DEVHUB_PERF, 'perf budget runs with `pnpm perf`');
test.describe.configure({ mode: 'serial', timeout: 120_000 });

let repo = process.env.DEVHUB_PERF_REPO ?? '';

test.beforeAll(() => {
  if (!repo) repo = makePerfRepo(join(mkdtempSync(join(tmpdir(), 'devhub-perf-')), 'big')).repo;
});

/** Watch for main-thread tasks over 50 ms (Chromium only; WebKit has no longtask entries). */
async function trackLongTasks(page: Page) {
  await page.evaluate(() => {
    const w = window as unknown as { __long: number[] };
    w.__long = [];
    try {
      new PerformanceObserver((l) =>
        l.getEntries().forEach((e) => w.__long.push(Math.round(e.duration))),
      ).observe({
        type: 'longtask',
        buffered: false,
      });
    } catch {
      /* not supported */
    }
  });
}
const longTasks = (page: Page) =>
  page.evaluate(() => (window as unknown as { __long: number[] }).__long);

async function addRepo(page: Page) {
  await page.goto(`/git#token=${E2E_TOKEN}`);
  const picker = page.getByLabel('Choose repo');
  const field = page.getByLabel('Repo path');
  await expect(picker.or(field)).toBeVisible();
  if (await picker.isVisible()) await picker.selectOption('add');
  await field.fill(repo);
  // Time from pressing Enter to the first commit row in the DOM, as the user sees it.
  await page.evaluate(() => {
    const w = window as unknown as { __t0: number; __first: Promise<number> };
    w.__first = new Promise((res) => {
      const mo = new MutationObserver(() => {
        if (document.querySelector('[data-testid=commit-list] [data-sha]')) {
          mo.disconnect();
          res(performance.now() - w.__t0);
        }
      });
      mo.observe(document.body, { childList: true, subtree: true });
    });
    document
      .querySelector('input[aria-label="Repo path"]')!
      .addEventListener('keydown', () => (w.__t0 = performance.now()), {
        once: true,
        capture: true,
      });
  });
  await field.press('Enter');
  await expect(field).toBeHidden();
  return page.evaluate(() => (window as unknown as { __first: Promise<number> }).__first);
}

/**
 * Time from the user's input (`start` event on `target`) to `selector` being in the DOM and
 * painted (next animation frame). Measured inside the page, so Playwright's own overhead is
 * not counted.
 */
async function timeTo(
  page: Page,
  act: () => Promise<void>,
  start: { event: 'keydown' | 'pointerdown'; key?: string },
  selector: string,
): Promise<number> {
  await page.evaluate(
    ({ selector, start }) => {
      const w = window as unknown as { __t0: number; __done: Promise<number> };
      w.__done = new Promise((res) => {
        const check = () => {
          if (!document.querySelector(selector)) return false;
          requestAnimationFrame(() => res(performance.now() - w.__t0));
          return true;
        };
        const mo = new MutationObserver(() => check() && mo.disconnect());
        const onStart = (e: Event) => {
          if (start.key && (e as KeyboardEvent).key.toLowerCase() !== start.key) return;
          window.removeEventListener(start.event, onStart, true);
          w.__t0 = performance.now();
          mo.observe(document.body, { childList: true, subtree: true, attributes: true });
        };
        window.addEventListener(start.event, onStart, true);
      });
    },
    { selector, start },
  );
  await act();
  return page.evaluate(() => (window as unknown as { __done: Promise<number> }).__done);
}

const median = (xs: number[]) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)]!;

test('page switch < 100 ms and Cmd+K < 50 ms', async ({ page }, info) => {
  test.skip(info.project.name !== 'chromium', 'timings are measured in Chromium');
  await page.goto(`/#token=${E2E_TOKEN}`);
  await expect(page.getByTestId('page-home')).toBeVisible();
  // First visit loads each page's chunk and data; the budget is for switching after that
  // ("from cache").
  for (const p of PAGES) {
    await page.getByTestId(`nav-${p.id}`).click();
    await expect(page.getByTestId(`page-${p.id}`)).toBeVisible();
  }
  const times: Record<string, number> = {};
  for (const p of PAGES) {
    // Leave the page first so the switch really mounts it.
    if (await page.getByTestId(`page-${p.id}`).isVisible())
      await page.getByTestId(p.id === 'home' ? 'nav-api' : 'nav-home').click();
    times[p.id] = await timeTo(
      page,
      () => page.getByTestId(`nav-${p.id}`).click(),
      { event: 'pointerdown' },
      `[data-testid="page-${p.id}"]`,
    );
  }
  const mod = process.platform === 'darwin' ? 'Meta' : 'Control';
  const palette: number[] = [];
  for (let i = 0; i < 5; i++) {
    palette.push(
      await timeTo(
        page,
        () => page.keyboard.press(`${mod}+k`),
        { event: 'keydown', key: 'k' },
        '[cmdk-input]',
      ),
    );
    await page.keyboard.press('Escape');
    await expect(page.locator('[cmdk-input]')).toBeHidden();
  }
  console.log(
    `page switch (ms): ${Object.entries(times)
      .map(([k, v]) => `${k} ${v.toFixed(0)}`)
      .join(', ')}`,
  );
  console.log(`Cmd+K (ms): ${palette.map((v) => v.toFixed(0)).join(', ')}`);
  for (const [id, ms] of Object.entries(times)) expect(ms, `switch to ${id}`).toBeLessThan(100);
  expect(median(palette)).toBeLessThan(50);
});

test('50k commits: first rows < 300 ms, smooth scroll', async ({ page }, info) => {
  test.skip(info.project.name !== 'chromium', 'timings are measured in Chromium');
  const visible = await addRepo(page);
  const history = page.getByTestId('history');
  await expect(history).toHaveAttribute('data-first-rows-ms', /\d+/);
  // The very first open of a repo without a commit-graph: git walks all 50k commits before the
  // first row. Reported, not budgeted; DevHub writes the graph right after this load.
  const coldFirstRows = Number(await history.getAttribute('data-first-rows-ms'));
  await expect(history).toHaveAttribute('data-done', 'true', { timeout: 60_000 });
  await expect(history).toContainText('50,000 commit');
  await expect
    .poll(() => existsSync(join(repo, '.git/objects/info/commit-graph')), { timeout: 30_000 })
    .toBe(true);
  // Budgeted: the history as it loads every other time (app start, branch moved). A new tag
  // moves a ref, so the core starts a fresh `git log` and the page reloads the history.
  const loads = () =>
    page.evaluate(() => performance.getEntriesByName('devhub:git-log:first-page').length);
  const before = await loads();
  execFileSync('git', ['-C', repo, 'tag', `perf-reload-${Date.now()}`]);
  await expect.poll(loads, { timeout: 15_000 }).toBeGreaterThan(before);
  await expect(history).toHaveAttribute('data-done', 'true', { timeout: 60_000 });
  const firstRows = Number(await history.getAttribute('data-first-rows-ms'));

  // PERF_PROFILE=<file.cpuprofile> saves a CPU profile of the scroll (open it in Chrome DevTools).
  const cdp = process.env.PERF_PROFILE ? await page.context().newCDPSession(page) : null;
  if (cdp) {
    await cdp.send('Profiler.enable');
    await cdp.send('Profiler.setSamplingInterval', { interval: 200 });
    await cdp.send('Profiler.start');
  }
  await trackLongTasks(page);
  // Scroll 300 px per frame for 240 frames (~4 s, ≈ 72k px, ~1,800 rows) and time every frame.
  const frames = await page.evaluate(async () => {
    const el = document.querySelector<HTMLElement>('[data-testid=commit-list]')!;
    const times: number[] = [];
    let last = performance.now();
    for (let i = 0; i < 240; i++) {
      el.scrollTop += 300;
      await new Promise((r) => requestAnimationFrame(r));
      const now = performance.now();
      times.push(now - last);
      last = now;
    }
    return times;
  });
  if (cdp) {
    const { profile } = await cdp.send('Profiler.stop');
    (await import('node:fs')).writeFileSync(process.env.PERF_PROFILE!, JSON.stringify(profile));
  }
  const sorted = [...frames].sort((a, b) => a - b);
  const p95 = sorted[Math.floor(sorted.length * 0.95)]!;
  const avgFps = 1000 / (frames.reduce((a, b) => a + b, 0) / frames.length);
  const long = await longTasks(page);
  const marks = await page.evaluate(() => {
    const t = (n: string) => performance.getEntriesByName(n).at(-1)?.startTime ?? NaN;
    return { fetchMs: Math.round(t('devhub:git-log:first-page') - t('devhub:git-log:start')) };
  });
  const report = {
    ...marks,
    coldFirstRowsMs: coldFirstRows,
    firstRowsMs: firstRows,
    enterToFirstRowMs: Math.round(visible),
    avgFps: Math.round(avgFps),
    p95FrameMs: Math.round(p95),
    longTasks: long,
  };
  console.log('[perf] 50k', JSON.stringify(report));
  await info.attach('perf-50k', {
    body: JSON.stringify(report, null, 2),
    contentType: 'application/json',
  });

  expect(firstRows).toBeLessThan(300);
  expect(avgFps).toBeGreaterThanOrEqual(55);
  expect(p95).toBeLessThan(25);
  expect(long.filter((d) => d > 100)).toEqual([]);
});

test('200-file commit opens without freezing', async ({ page }, info) => {
  test.skip(info.project.name !== 'chromium', 'timings are measured in Chromium');
  await addRepo(page);
  await trackLongTasks(page);
  const box = page.getByLabel('Search commits');
  await box.fill('perf: 200 files');
  await box.press('Enter');
  const row = page.getByTestId('commit-list').locator('[data-sha]').first();
  await expect(row).toContainText('perf: 200 files');
  const t0 = Date.now();
  await row.click();
  const detail = page.getByTestId('commit-detail');
  await expect(detail).toContainText('200 files');
  const openMs = Date.now() - t0;
  // Jump from the file list to the first diff; its editor mounts on arrival.
  const longAtOpen = [...(await longTasks(page))];
  await detail.locator('.filelist button').first().click();
  await expect(detail.locator('.cm-editor').first()).toBeVisible();
  const longAtFirstEditor = [...(await longTasks(page))];
  // Only the editors near the viewport are mounted.
  const mounted = await detail.locator('.cm-editor').count();

  // Scroll through all 200 sections; editors mount and unmount as they pass.
  const frames = await page.evaluate(async () => {
    const el = document.querySelector<HTMLElement>('[data-testid=commit-detail] .scroll')!;
    const times: number[] = [];
    let last = performance.now();
    while (el.scrollTop + el.clientHeight < el.scrollHeight - 2) {
      el.scrollTop += 400;
      await new Promise((r) => requestAnimationFrame(r));
      const now = performance.now();
      times.push(now - last);
      last = now;
      if (times.length > 2000) break;
    }
    return times;
  });
  const worst = Math.max(...frames);
  const long = await longTasks(page);
  const mountedAtEnd = await detail.locator('.cm-editor').count();
  const report = {
    longAtOpen,
    longAtFirstEditor,
    openMs,
    mountedAtOpen: mounted,
    mountedAtEnd,
    scrollFrames: frames.length,
    worstFrameMs: Math.round(worst),
    longTasks: long,
  };
  console.log('[perf] 200 files', JSON.stringify(report));
  await info.attach('perf-200-files', {
    body: JSON.stringify(report, null, 2),
    contentType: 'application/json',
  });

  expect(openMs).toBeLessThan(2000);
  expect(mounted).toBeLessThan(40);
  expect(mountedAtEnd).toBeLessThan(40);
  expect(long.filter((d) => d > 200)).toEqual([]);
});
