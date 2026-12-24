// Tool calls folded into one line, on the production build. Opt-in: `pnpm perf`.
import { expect, test } from '@playwright/test';
import { BLOCK_MS, longestBlock, longSession, open } from './long-session';

test.skip(!process.env.DEVHUB_PERF, 'perf budget runs with `pnpm perf`');
test.describe.configure({ timeout: 120_000 });
// Recording a trace copies the page at every step, which takes longer than what is measured here.
test.use({ trace: 'off' });

for (const n of [200, 390])
  test(`${n} tool calls in a row open and close without a freeze`, async ({ page }, info) => {
    // 390: about as many as there can be on the page.
    await open(page, [
      { kind: 'user', id: 'u', text: 'Go' },
      ...longSession(5000)
        .filter((x) => x.kind === 'tool')
        .slice(0, n),
    ]);
    await page.keyboard.press('Escape');
    const line = page.locator('.tools-h');
    await expect(line).toHaveText(`Ran ${n} commands`);
    const cards = page.getByTestId('tool-card').filter({ visible: true });
    const got: Record<string, number> = {};
    got.open = await longestBlock(page, () => line.click());
    await expect(cards).toHaveCount(n);
    got.scroll = await longestBlock(page, () =>
      page.evaluate(async () => {
        const m = document.querySelector('.msgs')!;
        for (let i = 0; i < 40; i++) {
          m.scrollTop -= 300;
          await new Promise((r) => setTimeout(r, 8));
        }
      }),
    );
    got.card = await longestBlock(page, () =>
      cards
        .nth(n / 2)
        .locator('.tool-h')
        .click(),
    );
    got.close = await longestBlock(page, () => line.evaluate((x) => (x as HTMLElement).click()));
    await expect(cards).toHaveCount(0);
    console.log(
      `${n} tool calls, longest block in ms (${info.project.name}):`,
      JSON.stringify(got),
    );
    for (const [name, ms] of Object.entries(got))
      expect(ms, name).toBeLessThan(n > 200 ? 1.5 * BLOCK_MS : BLOCK_MS);
  });
