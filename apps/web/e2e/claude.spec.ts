import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { E2E_TOKEN } from '../playwright.config';

// Runs against the scripted fake Agent SDK (DEVHUB_CLAUDE_FAKE=1): no model is called.
test.describe.configure({ mode: 'serial' });

let dir = '';
test.beforeAll(() => {
  dir = realpathSync(mkdtempSync(join(tmpdir(), 'devhub-e2e-claude-')));
  writeFileSync(join(dir, 'app.ts'), 'export const limit = 5;\n');
  writeFileSync(join(dir, '.env'), 'SECRET=hunter2\n');
});

async function openPage(page: Page) {
  await page.goto(`/claude#token=${E2E_TOKEN}`);
  await expect(page.getByTestId('page-claude')).toBeVisible();
}

async function openProject(page: Page) {
  const proj = page.getByRole('button', { name: basename(dir), exact: true });
  if (!(await proj.isVisible().catch(() => false))) {
    await page.getByRole('button', { name: '+ Add' }).click();
    await page.getByLabel('Project folder path').fill(dir);
    await page.getByLabel('Project folder path').press('Enter');
  } else if (!(await page.getByRole('button', { name: '+ New session' }).isVisible())) {
    await proj.click();
  }
  await expect(page.getByRole('button', { name: '+ New session' })).toBeVisible();
}

async function send(page: Page, text: string) {
  const box = page.getByLabel('Message to Claude');
  await box.fill(text);
  // Enter does nothing while the message before is still being sent.
  await expect(async () => {
    await box.press('Enter');
    await expect(box).toHaveValue('', { timeout: 200 });
  }).toPass({ timeout: 5000 });
}

test('a terminal session shows up, resumes, and an edit waits for approval', async ({ page }) => {
  await openPage(page);
  await openProject(page);
  await page.getByRole('listitem').filter({ hasText: 'auth module' }).click();
  const msgs = page.getByTestId('messages');
  await expect(msgs).toContainText('this session started in the terminal');
  // Background work is one short line of Claude's, not something the user typed.
  await expect(msgs).toContainText('Background work: "Run the tests" completed (exit code 0)');
  await expect(msgs).not.toContainText('task-notification');
  await expect(msgs.locator('.msg-u')).toHaveCount(1);
  // New sessions start in Auto (like Claude Code); Default asks before every change.
  await expect(page.getByRole('radio', { name: 'Auto' })).toBeChecked();
  await page.getByRole('radio', { name: 'Default' }).click();

  await send(page, 'edit app.ts limit = 5 => limit = 10');
  const card = page.getByTestId('approval');
  await expect(card).toBeVisible();
  await expect(card).toContainText('limit = 10'); // diff of the pending change
  expect(readFileSync(join(dir, 'app.ts'), 'utf8')).toContain('limit = 5');

  await card.getByRole('button', { name: 'Deny' }).click();
  await expect(card).toBeHidden();
  await expect(page.getByTestId('tool-card').last()).toContainText('Denied');
  expect(readFileSync(join(dir, 'app.ts'), 'utf8')).toContain('limit = 5');

  await send(page, 'edit app.ts limit = 5 => limit = 10');
  await page.getByTestId('approval').getByRole('button', { name: 'Allow', exact: true }).click();
  await expect(page.getByTestId('changed-files')).toContainText('app.ts');
  expect(readFileSync(join(dir, 'app.ts'), 'utf8')).toContain('limit = 10');
  await expect(page.getByTestId('usage')).toContainText('~$');
});

test('new session: plan panel, accept-edits mode, and .env stays blocked', async ({ page }) => {
  await openPage(page);
  await openProject(page);
  await page.getByRole('button', { name: '+ New session' }).click();
  await send(page, 'plan');
  await expect(page.getByTestId('todos')).toContainText('Creating RateLimitGuard'); // in-progress step shows its activeForm
  await expect(page.getByTestId('todos')).toContainText('Write tests');
  // The new session appears in the list once the SDK reports its id.
  await expect(page.getByRole('listitem').filter({ hasText: 'plan' })).toBeVisible();

  await page.getByRole('radio', { name: 'Accept edits' }).click();
  await send(page, 'edit app.ts limit = 10 => limit = 20');
  await expect(page.getByTestId('changed-files')).toContainText('app.ts');
  expect(readFileSync(join(dir, 'app.ts'), 'utf8')).toContain('limit = 20');
  await expect(page.getByTestId('approval')).toHaveCount(0);

  await send(page, 'read .env');
  await expect(page.getByTestId('tool-card').last()).toContainText('Denied');
  await expect(page.getByTestId('messages')).not.toContainText('hunter2');
  await expect(page.getByTestId('approval')).toHaveCount(0);
});

test('rename, tag and fork a session', async ({ page }) => {
  await openPage(page);
  await openProject(page);
  await page.getByRole('listitem').filter({ hasText: 'auth module' }).first().click();
  await page.getByRole('button', { name: 'Explain the auth module flow', exact: true }).click();
  await page.getByLabel('Session name').fill('Auth flow notes');
  await page.getByLabel('Session name').press('Enter');
  await expect(page.getByRole('listitem').filter({ hasText: 'Auth flow notes' })).toBeVisible();

  await page.getByRole('button', { name: '+ Tag' }).click();
  await page.getByLabel('Tag', { exact: true }).fill('DEV-142');
  await page.getByLabel('Tag', { exact: true }).press('Enter');
  await expect(page.getByRole('listitem').filter({ hasText: 'DEV-142' })).toBeVisible();

  await page.getByRole('button', { name: 'Fork' }).click();
  await expect(page.getByRole('listitem').filter({ hasText: '(fork)' })).toBeVisible();
});

test('a git command gets an Undo button; a command DevHub cannot read asks outside Auto', async ({
  page,
}) => {
  const env = {
    ...process.env,
    GIT_AUTHOR_NAME: 't',
    GIT_AUTHOR_EMAIL: 't@t',
    GIT_COMMITTER_NAME: 't',
    GIT_COMMITTER_EMAIL: 't@t',
  };
  const git = (...a: string[]) => execFileSync('git', a, { cwd: dir, env }).toString().trim();
  const app = () => readFileSync(join(dir, 'app.ts'), 'utf8');
  writeFileSync(join(dir, '.gitignore'), '.env\n');
  git('init', '-q', '-b', 'main');
  git('add', '.');
  git('commit', '-q', '-m', 'one');
  writeFileSync(join(dir, 'app.ts'), 'export const limit = 42;\n');
  git('commit', '-q', '-am', 'two');
  writeFileSync(join(dir, 'app.ts'), 'export const limit = 43;\n'); // not committed

  await openPage(page);
  await openProject(page);
  await page.getByRole('button', { name: '+ New session' }).click();
  await expect(page.getByRole('radio', { name: 'Auto' })).toBeChecked();
  await send(page, 'bash git reset --hard HEAD~1');
  const card = page.getByTestId('tool-card').last();
  await expect(card).toContainText('git reset');
  await expect.poll(app).not.toContain('limit = 4');

  // On the folded line, without opening it.
  const group = page.getByTestId('tool-group').last();
  const undo = group.locator('.tools-h').getByRole('button', { name: '↶ Undo' });
  await undo.click();
  const dlg = page.getByTestId('confirm');
  await expect(dlg).toContainText('git reset --hard HEAD~1');
  await expect(group.locator('.tools-b')).toBeHidden();
  await dlg.getByRole('button', { name: 'Undo' }).click();
  await expect.poll(app).toContain('limit = 43');
  await expect(undo).toBeHidden();

  // Changed my mind: Redo puts back what the command did, and Undo comes back.
  // Opened, the button is on the command itself.
  await group.locator('.tools-h').click();
  await expect(undo).toBeHidden();
  const redo = card.getByRole('button', { name: '↷ Redo' });
  await redo.click();
  await expect(dlg).toContainText('Redo');
  await dlg.getByRole('button', { name: 'Redo' }).click();
  await expect.poll(app).not.toContain('limit = 43');
  await expect(card.getByRole('button', { name: '↶ Undo' })).toBeVisible();
  await card.getByRole('button', { name: '↶ Undo' }).click();
  await dlg.getByRole('button', { name: 'Undo' }).click();
  await expect.poll(app).toContain('limit = 43');

  // Auto never stops for these; a blocked rule holds even through a variable.
  const approval = page.getByTestId('approval');
  await send(page, 'bash $TOOL --version');
  await expect(page.getByTestId('tool-card').last()).toContainText('✓');
  await send(page, 'bash x=rm; $x -rf /tmp/devhub-e2e-nope');
  await expect(page.getByTestId('tool-card').last()).toContainText('Denied');
  await expect(approval).toHaveCount(0);

  await page.getByRole('radio', { name: 'Default' }).click();
  await send(page, 'bash $TOOL --version');
  await expect(approval).toContainText('variable');
  await approval.getByRole('button', { name: 'Deny' }).click();
  await expect(approval).toBeHidden();
  await expect(page.getByTestId('tool-card').last()).toContainText('Denied');
});

test("Claude's question: pick with a click or a key, Claude's pick marked, several questions", async ({
  page,
}) => {
  await openPage(page);
  await openProject(page);
  await page.getByRole('button', { name: '+ New session' }).click();
  // Auto mode: the question still reaches the user, as a picker (no Allow button).
  await expect(page.getByRole('radio', { name: 'Auto' })).toBeChecked();
  const t0 = Date.now();
  await send(page, 'ask');
  const card = page.getByTestId('question');
  await expect(card).toBeVisible();
  const shownMs = Date.now() - t0;
  await expect(card).toContainText('Which base branch?');
  await expect(card.getByRole('button', { name: 'Allow' })).toHaveCount(0);
  const opts = card.getByTestId('q-opt');
  await expect(opts).toHaveCount(3);
  // Claude's pick: badge, starts highlighted, "(Recommended)" not shown as text.
  await expect(opts.first()).toContainText('release-2.4Recommended');
  await expect(opts.first()).toContainText('same release branch as DEV-151');
  await expect(opts.first()).toHaveClass(/cur/);
  await expect(card).not.toContainText('(Recommended)');
  // The picker has the keyboard: ↓ then Enter picks the second option and sends it.
  await expect(card.getByRole('radiogroup')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(opts.nth(1)).toHaveClass(/cur/);
  await page.keyboard.press('Enter');
  await expect(card).toBeHidden();
  await expect(page.getByTestId('tool-card').last()).toContainText('→ next-major');
  await expect(page.getByTestId('messages')).toContainText('next-major');

  // A letter key picks directly.
  await send(page, 'ask');
  await expect(card).toBeVisible();
  await page.keyboard.press('c');
  await expect(card).toBeHidden();

  // Own words.
  await send(page, 'ask');
  await card.getByTestId('q-own').fill('ตัดจาก hotfix/2.4.1');
  await card.getByTestId('q-own').press('Enter');
  await expect(card).toBeHidden();
  await expect(page.getByTestId('messages')).toContainText('hotfix/2.4.1');

  // Several questions: pick each (one is multi-select), then send.
  await send(page, 'ask many');
  await expect(card.locator('.q-block')).toHaveCount(2);
  const sendBtn = card.getByRole('button', { name: 'Send answer' });
  await expect(sendBtn).toBeDisabled();
  await card.getByRole('radio', { name: /release-2\.4/ }).click();
  await expect(card).toBeVisible(); // not sent until every question is answered
  await card.getByRole('checkbox', { name: /Integration/ }).click();
  await card.getByRole('checkbox', { name: /Unit/ }).click();
  await expect(card.getByRole('checkbox', { name: /Unit/ })).toHaveAttribute(
    'aria-checked',
    'true',
  );
  await sendBtn.click();
  await expect(card).toBeHidden();
  // Claude's order, not the click order.
  await expect(page.getByTestId('messages')).toContainText('Unit, Integration');

  // Skip.
  await send(page, 'ask');
  await card.getByRole('button', { name: 'Skip' }).click();
  await expect(card).toBeHidden();
  await expect(page.getByTestId('tool-card').last()).toContainText('Skipped');

  // Long details are shown in full, not cut, so they help decide.
  await send(page, 'ask long');
  await expect(card).toContainText('(the task has no estimate yet)');
  await expect(opts.first()).toContainText(
    'same release branch as DEV-151; fix one query + a failing test first + review and checks, done today',
  );
  await expect(opts.nth(1)).toContainText(
    'day 1 fix + test + review, day 2 checks on staging + close',
  );
  const desc = opts.first().locator('.q-desc');
  expect(
    await desc.evaluate(
      (e) => e.scrollWidth <= e.clientWidth && getComputedStyle(e).textOverflow !== 'ellipsis',
    ),
  ).toBe(true);
  await page.keyboard.press('a');
  await expect(card).toBeHidden();
  await expect(page.getByTestId('tool-card').last()).toContainText('→ release-2.4, 1 day');

  // Shows quickly (fake SDK round trip included).
  expect(shownMs).toBeLessThan(1500);
});

test('the running bar shows commands and background tasks, and stops them', async ({ page }) => {
  await openPage(page);
  await openProject(page);
  await page.getByRole('button', { name: '+ New session' }).click();
  const rows = page.getByTestId('running-row');

  // A background command goes on after Claude's turn.
  await send(page, 'background pnpm dev');
  await expect(rows).toHaveCount(1);
  await expect(rows).toContainText('Start the dev server');
  await expect(rows).toContainText('pnpm dev');
  await expect(rows).toContainText('background');
  await expect(page.locator('.thinking')).toBeHidden();
  await expect(rows.locator('.run-time')).toHaveText(/^[2-9]s$/); // it ticks

  // A second one, in the turn itself.
  await send(page, 'slow pnpm test');
  await expect(rows).toHaveCount(2);
  const toggle = page.getByRole('button', { name: /2 running/ });
  await toggle.click();
  await expect(rows).toHaveCount(0);
  await toggle.click();

  await page.getByRole('button', { name: 'Stop Start the dev server' }).click();
  await expect(rows).toHaveCount(1);
  await expect(rows).toContainText('pnpm test');
  await page.getByRole('button', { name: "Stop Run the test suite and Claude's turn" }).click();
  await expect(page.getByTestId('running')).toBeHidden();
  await expect(page.locator('.thinking')).toBeHidden();
});

test('the model picker shows the model in use and changes it', async ({ page }) => {
  await openPage(page);
  await openProject(page);
  await page.getByRole('button', { name: '+ New session' }).click();
  const button = page.getByRole('button', { name: /^Model: / });
  await expect(button).toContainText('Large 2');
  await expect(button).toContainText('Medium');

  // Picked before the session starts.
  await button.click();
  await page.getByRole('menuitemradio', { name: 'Small 2' }).click();
  await expect(button).toContainText('Small 2');
  await expect(button).toBeFocused();
  await send(page, 'hello model');
  await expect(page.getByTestId('messages')).toContainText('Got it: hello model');
  await expect(button).toContainText('Small 2');

  // The picker and Send stay on one line, whatever the width.
  for (const width of [1100, 1280, 1440, 1700]) {
    await page.setViewportSize({ width, height: 900 });
    const [a, b] = [
      await button.boundingBox(),
      await page.getByRole('button', { name: 'Send ↵' }).boundingBox(),
    ];
    expect(b!.x).toBeGreaterThan(a!.x);
    expect(Math.abs(a!.y + a!.height / 2 - b!.y - b!.height / 2)).toBeLessThan(3);
  }

  // Changed while the session is open; the effort stays open to choose.
  await button.click();
  await page.getByRole('menuitemradio', { name: 'High', exact: true }).click();
  await expect(button).toContainText('High');
  await page.getByRole('menuitemradio', { name: 'Default (recommended)' }).click();
  await expect(button).toContainText('Large 2');

  // An older model without Auto mode: the mode shown is the one that applies.
  await button.click();
  await page.getByRole('menuitem', { name: 'More models' }).click();
  await page.getByRole('menuitemradio', { name: /^Small 1/ }).click();
  await expect(button).toContainText('Small 1');
  await expect(page.getByRole('radio', { name: 'Default' })).toBeChecked();
  await button.click();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toBeHidden();
});

test('text not sent yet stays: other pages, other sessions, a reload', async ({ page }) => {
  await openPage(page);
  await openProject(page);
  await page.getByRole('button', { name: '+ New session' }).click();
  const box = page.getByLabel('Message to Claude');
  await box.fill('half a thought');
  await page.getByRole('link', { name: /Dashboard/ }).click();
  await expect(page.getByTestId('page-claude')).toBeHidden();
  await page.getByRole('link', { name: /Claude/ }).click();
  await expect(box).toHaveValue('half a thought');

  // Each session has its own.
  await page.getByRole('listitem').filter({ hasText: 'hello model' }).first().click();
  await expect(box).toHaveValue('');
  await box.fill('for the other one');
  await page.getByRole('button', { name: '+ New session' }).click();
  await expect(box).toHaveValue('half a thought');
  await page.reload();
  await expect(box).toHaveValue('half a thought');
  await page.getByRole('listitem').filter({ hasText: 'hello model' }).first().click();
  await expect(box).toHaveValue('for the other one');

  // Sending is what clears it.
  await page.getByRole('button', { name: '+ New session' }).click();
  await send(page, 'draft sent');
  await expect(page.getByTestId('messages')).toContainText('Got it: draft sent');
  await expect(box).toHaveValue('');
});

test('attach files: pick, paste a picture, drop, remove; .env is refused', async ({ page }) => {
  await openPage(page);
  await openProject(page);
  await page.getByRole('button', { name: '+ New session' }).click();
  const box = page.getByLabel('Message to Claude');
  const composer = page.locator('.composer');
  const chips = composer.getByTestId('attachment');
  const names = chips.locator('.att-name');
  await page
    .getByTestId('attach-input')
    .setInputFiles({ name: 'notes.md', mimeType: 'text/markdown', buffer: Buffer.from('# hi') });
  await expect(names).toHaveText(['notes.md']);

  /** What the browser does on ⌘V or a drop, with one file made in the page. */
  const give = (kind: 'paste' | 'drop', name: string) =>
    box.evaluate(
      async (el, [kind, name]) => {
        const data = new DataTransfer();
        if (name.endsWith('.png')) {
          const c = document.createElement('canvas');
          c.width = 900;
          c.height = 3000;
          c.getContext('2d')!.fillRect(5, 5, 20, 20);
          const blob = await new Promise<Blob | null>((r) => c.toBlob(r, 'image/png'));
          data.items.add(new File([blob!], name, { type: 'image/png' }));
        } else data.items.add(new File(['x=1'], name, { type: 'text/plain' }));
        const init = { bubbles: true, cancelable: true };
        el.dispatchEvent(
          kind === 'paste'
            ? new ClipboardEvent('paste', { ...init, clipboardData: data })
            : new DragEvent('drop', { ...init, dataTransfer: data }),
        );
      },
      [kind, name] as const,
    );
  await give('paste', 'image.png');
  await expect(names).toHaveText(['notes.md', 'image.png']);
  await expect(chips.nth(1).locator('img')).toBeVisible();
  await give('drop', 'data.txt');
  await expect(chips).toHaveCount(3);
  await give('drop', '.env');
  await expect(page.getByText('DevHub never sends .env files to Claude')).toBeVisible();
  await composer.getByRole('button', { name: 'Remove data.txt' }).click();
  await expect(names).toHaveText(['notes.md', 'image.png']);

  await send(page, 'compare these');
  await expect(chips).toHaveCount(0);
  const msgs = page.getByTestId('messages');
  await expect(msgs.locator('.msg-u')).toHaveText('compare these');
  await expect(msgs.locator('.msg-u-wrap').getByTestId('attachment')).toHaveCount(2);
  await expect(msgs).toContainText('(images: 1)');

  // A picture opens large, a text file in the viewer.
  await msgs.locator('.msg-u-wrap').getByRole('button', { name: 'image.png' }).click();
  const large = page.getByTestId('image-view').getByRole('img');
  await expect(large).toBeVisible();
  // Whole and in the middle, like the pictures of a task.
  const b = (await large.boundingBox())!;
  const win = page.viewportSize()!;
  expect(b.y).toBeGreaterThanOrEqual(0);
  expect(b.y + b.height).toBeLessThanOrEqual(win.height);
  expect(Math.abs(b.x + b.width / 2 - win.width / 2)).toBeLessThan(2);
  await page.keyboard.press('Escape');
  await msgs.locator('.msg-u-wrap').getByRole('button', { name: 'notes.md' }).click();
  await expect(page.getByTestId('file-view')).toContainText('# hi');
  await page.keyboard.press('Escape');

  // The same after a reload, from the saved session.
  await page.reload();
  await expect(msgs.locator('.msg-u')).toHaveText('compare these');
  await expect(msgs.locator('.msg-u-wrap').locator('img')).toBeVisible();
});

test('the suggested next prompt is the placeholder and Tab takes it', async ({ page }) => {
  await openPage(page);
  await openProject(page);
  await page.getByRole('button', { name: '+ New session' }).click();
  await send(page, 'one');
  const msgs = page.getByTestId('messages');
  await expect(msgs).toContainText('Got it: one');
  await send(page, 'two');
  const box = page.getByLabel('Message to Claude');
  await expect(box).toHaveAttribute('placeholder', 'run the tests');
  // Not over what is being typed: there Tab moves on as usual.
  await box.fill('x');
  await expect(page.getByRole('button', { name: 'Use the suggestion' })).toBeHidden();
  await box.fill('');
  await box.press('Tab');
  await expect(box).toHaveValue('run the tests');
  await expect(box).toBeFocused();
  await box.press('Enter');
  await expect(msgs).toContainText('Got it: run the tests');
});

test('the message box is white in the light theme and its text can be read', async ({ page }) => {
  await openPage(page);
  await openProject(page);
  const box = page.locator('.composer-box');
  const text = box.locator('textarea');
  const look = (theme: string) =>
    text.evaluate((el, v) => {
      document.documentElement.setAttribute('data-theme', v);
      return {
        box: getComputedStyle(el.closest('.composer-box')!).backgroundColor,
        text: getComputedStyle(el).color,
        hint: getComputedStyle(el, '::placeholder').color,
      };
    }, theme);
  expect(await look('light')).toEqual({
    box: 'rgb(255, 255, 255)',
    text: 'rgb(20, 22, 28)',
    hint: 'rgb(101, 105, 114)',
  });
  expect((await look('dark')).box).toBe('rgb(23, 26, 34)');
});

test('answers are formatted, in both themes, and their links open', async ({ page }) => {
  await openPage(page);
  await openProject(page);
  await page.getByRole('button', { name: '+ New session' }).click();
  await page.evaluate(() => {
    const w = window as unknown as { opened: string[] };
    w.opened = [];
    window.open = (u) => (w.opened.push(String(u)), null);
  });
  await send(
    page,
    [
      '**Done** `app.ts:1`',
      '',
      '| Branch | Commit |',
      '| --- | --- |',
      '| `main` | 1a2b |',
      '',
      '```ts',
      'const limit = 5; // max',
      '```',
      '[docs](https://example.com/docs) and `missing.ts`',
    ].join('\n'),
  );
  const answer = page.getByTestId('messages').locator('.msg-text');
  await expect(answer.locator('strong')).toHaveText('Done');
  await expect(answer.locator('th')).toHaveText(['Branch', 'Commit']);
  const kw = answer.getByTestId('code-block').locator('.tk-kw');
  await expect(kw).toHaveText('const');

  const look = () =>
    answer.evaluate((el) => {
      const css = (s: string) => getComputedStyle(el.querySelector(s)!);
      return [css('.tk-kw').color, css('td code').backgroundColor, css('td code').color];
    });
  const theme = (v: string) =>
    page.evaluate((v) => document.documentElement.setAttribute('data-theme', v), v);
  await theme('dark');
  const dark = await look();
  await theme('light');
  const light = await look();
  for (const i of [0, 1, 2]) expect(dark[i]).not.toBe(light[i]);

  await answer.getByRole('button', { name: 'app.ts:1' }).click();
  const view = page.getByTestId('file-view');
  await expect(view).toContainText('export const limit');
  await expect(view.locator('.cm-target')).toContainText('export const limit');
  await view.getByRole('button', { name: 'Close' }).click();
  await answer.getByRole('link', { name: 'docs' }).click();
  expect(await page.evaluate(() => (window as unknown as { opened: string[] }).opened)).toEqual([
    'https://example.com/docs',
  ]);
  await answer.getByRole('button', { name: 'missing.ts' }).click();
  await expect(page.getByText('File not found: missing.ts')).toBeVisible();
});

test('a new session is in the list from its first second', async ({ page }) => {
  // Claude Code has it in its own list only later.
  await page.route(/\/projects\/\d+\/sessions$/, (r) => r.fulfill({ json: [] }));
  await page.goto(`/claude#token=${E2E_TOKEN}`);
  await openProject(page);
  await expect(page.getByText('No sessions yet')).toBeVisible();
  await page.getByRole('button', { name: '+ New session' }).click();
  await send(page, 'slow pnpm check');
  await expect(page.getByRole('listitem')).toHaveText([/slow pnpm check/]);
  await expect(page.getByText('No sessions yet')).toHaveCount(0);
  // Stopped for sure: a run left working would keep Claude Code from being updated.
  const stop = page.getByTestId('chat').getByRole('button', { name: 'Stop', exact: true });
  await stop.first().click();
  await expect(stop).toHaveCount(0);
});

test('tool calls in a row are one line that opens; what is open stays open', async ({ page }) => {
  const tool = (id: string, name: string, input: object, more = {}) => ({
    kind: 'tool',
    id,
    name,
    input,
    status: 'ok',
    result: `result of ${id}`,
    ...more,
  });
  const items = [
    { kind: 'user', id: 'u1', text: 'Go' },
    ...Array.from({ length: 250 }, (_, i) => tool(`b${i}`, 'Bash', { command: `echo ${i}` })),
    { kind: 'assistant', id: 'a1', text: 'First part done' },
    tool('e1', 'Edit', { file_path: '/x/mod.rs' }, { lines: [12, 17] }),
    tool('e2', 'Edit', { file_path: '/x/mod.rs' }, { lines: [1, 0] }),
    tool('b-bad', 'Bash', { command: 'false' }, { status: 'error' }),
    tool('b-no', 'Bash', { command: 'rm -rf /' }, { status: 'denied' }),
    { kind: 'assistant', id: 'a2', text: 'Second part done' },
    tool('r1', 'Read', { file_path: '/x/<img src=x onerror=alert(1)>.png' }),
  ];
  await page.route(/\/claude\/projects\/\d+\/sessions$/, (r) =>
    r.fulfill({
      json: [{ id: 'tools', title: 'Many tools', lastModified: 1, customTitle: false }],
    }),
  );
  await page.route(/\/claude\/projects\/\d+\/sessions\/[^/]+$/, (r) =>
    r.fulfill({
      json: {
        items,
        usage: { inputTokens: 0, outputTokens: 0, cacheReadTokens: 0, costUsd: null },
      },
    }),
  );
  await openPage(page);
  await openProject(page);
  await page.getByRole('listitem').filter({ hasText: 'Many tools' }).click();
  const groups = page.getByTestId('tool-group');
  // Folded calls take no room, so older rows are there without asking for them.
  await expect(groups).toHaveCount(3);
  await expect(groups.nth(0).locator('.tools-h')).toHaveText('Ran 250 commands');
  await expect(page.getByText('Go', { exact: true })).toBeVisible();
  const edits = groups.nth(1);
  await expect(edits.locator('.tools-h')).toContainText('Edited mod.rs, ran a command');
  for (const x of ['+13', '−17', '1 failed', '1 denied'])
    await expect(edits.locator('.tools-h')).toContainText(x);
  await expect(page.getByTestId('tool-card').filter({ visible: true })).toHaveCount(0);

  // One click for the list, one for a card. Works with the keyboard too.
  await edits.locator('.tools-h').click();
  await expect(edits.getByTestId('tool-card').filter({ visible: true })).toHaveCount(4);
  await expect(page.getByText('result of e1')).toBeHidden();
  await edits.getByText('/x/mod.rs').first().click();
  await expect(page.getByText('result of e1')).toBeVisible();
  await edits.locator('.tools-h').focus();
  await page.keyboard.press('Enter');
  await expect(page.getByText('result of e1')).toBeHidden();
  // A single call opens at once, and a file name is only text.
  await groups.nth(2).locator('.tools-h').click();
  await expect(page.getByText('result of r1')).toBeVisible();
  await expect(page.locator('.msgs img')).toHaveCount(0);

  // Find goes into a closed group and a closed card; the label of the group is not searched.
  await page.keyboard.press('ControlOrMeta+f');
  const input = page.getByRole('textbox', { name: 'Find in this session' });
  await input.fill('result of b77');
  await expect(page.getByTestId('find-count')).toHaveText('1/1');
  await expect(page.getByText('result of b77')).toBeInViewport();
  await input.fill('250 commands');
  await expect(page.getByTestId('find-count')).toHaveText('No results');
});

test('find text in a session: count, next, previous, older rows, closed tool cards', async ({
  page,
}) => {
  // A long transcript: only the newest rows are on the page at first.
  const items = Array.from({ length: 1500 }, (_, i) =>
    i % 3 === 2
      ? {
          kind: 'tool',
          id: `t${i}`,
          name: 'Bash',
          input: { command: `echo ${i}` },
          status: 'ok',
          result: i === 1400 ? 'needle in the output' : 'done',
        }
      : {
          kind: i % 3 ? 'assistant' : 'user',
          id: `m${i}`,
          text: i === 1 ? 'An old **Need**le here' : i === 1498 ? 'The last needle' : `Row ${i}`,
        },
  );
  await page.route(/\/claude\/projects\/\d+\/sessions$/, (r) =>
    r.fulfill({
      json: [{ id: 'long', title: 'A long session', lastModified: 1, customTitle: false }],
    }),
  );
  await page.route(/\/claude\/projects\/\d+\/sessions\/[^/]+$/, (r) =>
    r.fulfill({
      json: {
        items,
        usage: { inputTokens: 0, outputTokens: 0, cacheReadTokens: 0, costUsd: null },
      },
    }),
  );
  await openPage(page);
  await openProject(page);
  await page.getByRole('listitem').filter({ hasText: 'A long session' }).click();
  const msgs = page.getByTestId('messages');
  await expect(msgs).toContainText('The last needle');
  await expect(msgs).not.toContainText('An old');

  await page.getByLabel('Message to Claude').focus();
  await page.keyboard.press('ControlOrMeta+f');
  const input = page.getByRole('textbox', { name: 'Find in this session' });
  await expect(input).toBeFocused();
  const count = page.getByTestId('find-count');
  await input.fill('needle');
  await expect(count).toHaveText('3/3');
  await expect(page.getByText('The last needle')).toBeInViewport();

  await input.press('Shift+Enter');
  await expect(count).toHaveText('2/3');
  await expect(page.getByText('needle in the output')).toBeInViewport();
  await page.getByRole('button', { name: 'Previous match' }).click();
  await expect(count).toHaveText('1/3');
  await expect(page.getByText('An old Needle here')).toBeInViewport();
  // The rows in between are not on the page, but can be asked for.
  await expect(msgs).not.toContainText('The last needle');
  expect(await msgs.locator('[data-row]').count()).toBeLessThan(200);
  // Only what is on screen is painted, and what was painted before is gone.
  const painted = () =>
    page.evaluate(() =>
      ['chat-find', 'chat-find-current'].map((k) =>
        [...CSS.highlights.get(k)!].map((r) => (r as Range).toString()),
      ),
    );
  expect(await painted()).toEqual([[], ['Needle']]);
  await input.press('Shift+Enter');
  await expect(count).toHaveText('3/3');
  await input.press('Enter');
  await expect(count).toHaveText('1/3');

  // Typing on stays at the same place; a very common letter paints a screenful, not thousands.
  await input.fill('');
  await input.pressSequentially('o');
  await expect(count).toHaveText(/^\d+\/\d{4}$/);
  const [others, now] = await painted();
  expect(now).toHaveLength(1);
  expect(others!.length).toBeLessThan(200);
  await input.fill('needle');
  await expect(count).toHaveText(/\/3$/);
  await expect
    .poll(async () => (await painted()).flat().every((x) => /^needle$/i.test(x)))
    .toBe(true);

  // Rows that come in above or below do not move what is being read.
  await input.fill('An old');
  await expect(count).toHaveText('1/1');
  const old = page.getByText('An old Needle here');
  await expect(old).toBeInViewport();
  const y = (await old.boundingBox())!.y;
  await page.getByRole('button', { name: /^Show later messages/ }).evaluate((b) => {
    (b as HTMLButtonElement).click();
  });
  await expect(msgs).toContainText('Row 120');
  expect(Math.abs((await old.boundingBox())!.y - y)).toBeLessThan(2);
  await page.getByRole('button', { name: 'Go to the newest' }).click();
  await expect(page.getByText('The last needle')).toBeInViewport();
  const top = page.getByText('Row 1401', { exact: true });
  await top.scrollIntoViewIfNeeded();
  const before = (await top.boundingBox())!.y;
  await page.getByRole('button', { name: /^Show earlier messages/ }).evaluate((b) => {
    (b as HTMLButtonElement).click();
  });
  await expect(msgs).toContainText('Row 1302');
  expect(Math.abs((await top.boundingBox())!.y - before)).toBeLessThan(2);

  await input.fill('no such text');
  await expect(count).toHaveText('No results');
  await input.press('Escape');
  await expect(page.getByTestId('find-bar')).toHaveCount(0);
  await expect(page.getByLabel('Message to Claude')).toBeFocused();
  expect(await page.evaluate(() => CSS.highlights.has('chat-find'))).toBe(false);
});

test('a folder that brings its own settings asks for trust once', async ({ page }) => {
  const own = realpathSync(mkdtempSync(join(tmpdir(), 'devhub-e2e-trust-')));
  writeFileSync(join(own, '.mcp.json'), '{}');
  await openPage(page);
  let asked = 0;
  page.on('request', (r) => {
    if (r.url().endsWith('/models')) asked++;
  });
  await page.getByRole('button', { name: '+ Add' }).click();
  await page.getByLabel('Project folder path').fill(own);
  await page.getByLabel('Project folder path').press('Enter');
  const card = page.getByTestId('trust');
  await expect(card).toContainText('.mcp.json');
  await expect(page.getByLabel('Message to Claude')).toHaveCount(0);
  expect(asked).toBe(0); // listing the models would start Claude Code there
  await card.getByRole('button', { name: 'Trust this folder' }).click();
  await expect(card).toHaveCount(0);
  await send(page, 'hello');
  await expect(page.getByTestId('messages')).toContainText('hello');

  await page.reload();
  await expect(page.getByLabel('Message to Claude')).toBeVisible();
  await expect(card).toHaveCount(0);
});
