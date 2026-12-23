import { createServer, type Server } from 'node:http';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test, type Page } from '@playwright/test';
import { E2E_TOKEN } from '../playwright.config';

test.describe.configure({ mode: 'serial' });

const FIX = fileURLToPath(new URL('../../../crates/devhub-core/tests/fixtures', import.meta.url));
let echo: Server;
let base = '';
let files: { collection: string; env: string };
let name = '';

test.beforeAll(async ({ browserName: _b }, info) => {
  echo = createServer((req, res) => {
    let body = '';
    req.on('data', (d: Buffer) => (body += d));
    req.on('end', () => {
      if (req.url?.startsWith('/api-json')) {
        res.writeHead(200, { 'content-type': 'application/json' });
        const sp = new URL(req.url, 'http://x').searchParams;
        return res.end(JSON.stringify(openApiSpec(sp.get('t'), Number(sp.get('n') ?? 0))));
      }
      if (req.url?.includes('/page')) {
        res.writeHead(200, { 'content-type': 'text/html' });
        return res.end('<h1 id="t">Hello preview</h1><script>document.title="pwned"</script>');
      }
      res.writeHead(200, {
        'content-type': 'application/json',
        'set-cookie': 'sid=abc; Path=/; HttpOnly',
      });
      res.end(JSON.stringify({ method: req.method, url: req.url, headers: req.headers, body }));
    });
  });
  await new Promise<void>((r) => echo.listen(0, '127.0.0.1', () => r()));
  base = `http://127.0.0.1:${(echo.address() as { port: number }).port}`;
  // Each browser project imports its own copy so the two runs never share an environment.
  name = `Customer Portal ${info.project.name}`;
  const dir = mkdtempSync(join(tmpdir(), 'devhub-e2e-api-'));
  const col = JSON.parse(readFileSync(join(FIX, 'postman-collection.json'), 'utf8')) as {
    info: { name: string };
  };
  col.info.name = name;
  const env = JSON.parse(readFileSync(join(FIX, 'postman-environment.json'), 'utf8')) as {
    values: { key: string; value: string }[];
  };
  env.values.find((v) => v.key === 'baseUrl')!.value = `${base}/api/v1`;
  files = {
    collection: join(dir, 'c.postman_collection.json'),
    env: join(dir, 'e.postman_environment.json'),
  };
  writeFileSync(files.collection, JSON.stringify(col));
  writeFileSync(files.env, JSON.stringify(env));
});

test.afterAll(() => echo.close());

/** A NestJS-style OpenAPI document (bearer auth declared, no servers). */
function openApiSpec(title: string | null, extra = 0) {
  // `extra` more operations, for the search performance test.
  const more = Object.fromEntries(
    Array.from({ length: extra }, (_, i) => [
      `/orders/find/item${i}`,
      { post: { tags: ['Bulk'], operationId: `Bulk_getItem${i}`, responses: {} } },
    ]),
  );
  return {
    openapi: '3.0.0',
    info: { title: title ?? 'Acme API', version: '1' },
    tags: [{ name: 'Acme Orders' }],
    paths: {
      '/orders/find/case': {
        post: {
          tags: ['Acme Orders'],
          operationId: 'OrdersController_getCase',
          requestBody: {
            content: {
              'application/json': {
                schema: { type: 'object', properties: { org: { type: 'string', example: 'dev' } } },
              },
            },
          },
          responses: {},
        },
      },
      '/orders/find/invoice': {
        post: {
          tags: ['Acme Orders'],
          operationId: 'OrdersController_getInvoice',
          responses: {},
        },
      },
      ...more,
    },
    components: { securitySchemes: { 'access-token': { type: 'http', scheme: 'bearer' } } },
  };
}

async function openPage(page: Page) {
  await page.goto(`/collections#token=${E2E_TOKEN}`);
  await expect(page.getByTestId('page-api')).toBeVisible();
}

const collection = (page: Page) => page.getByTestId(`collection-${name}`);

async function openLogin(page: Page) {
  const col = collection(page);
  await col.getByRole('treeitem', { name: /Auth/ }).first().click();
  await col.getByRole('treeitem', { name: /Login/ }).click();
  await page.getByLabel('Environment', { exact: true }).selectOption('Staging');
}

test('import a Postman collection + environment, send, and keep secrets masked', async ({
  page,
}) => {
  await openPage(page);
  await page.getByRole('button', { name: 'Import' }).first().click();
  await page.getByLabel('Postman file').setInputFiles([files.collection, files.env]);
  await expect(page.getByTestId('import-warnings')).toContainText('script');
  await page.keyboard.press('Escape');
  await expect(collection(page)).toBeVisible();
  await expect(collection(page).getByRole('treeitem')).toHaveCount(4); // root + Auth + Orders + Health (folders closed)

  await openLogin(page);
  await expect(page.getByLabel('URL', { exact: true })).toHaveValue('{{baseUrl}}/auth/login');
  await page.getByTestId('send').click();
  const resp = page.getByTestId('response-panel');
  await expect(page.getByTestId('resp-status')).toHaveText('200 OK');
  await expect(resp).toContainText('qa@example.com');
  // The secret password reached the API but the UI shows it masked.
  await expect(resp.locator('.cm-content')).toContainText('••••••');
  await expect(resp).not.toContainText('s3cret-Passw0rd');
  await expect(page.getByTestId('timing')).toContainText('TTFB');
  await resp.getByRole('radio', { name: /Cookies/ }).click();
  await expect(resp).toContainText('HttpOnly');
  // The imported Login test script ran in the sandbox: pm.test passed.
  await resp.getByRole('radio', { name: /Tests 1\/1/ }).click();
  await expect(resp.getByTestId('test-result')).toHaveText(/PASS\s+ok/);

  // History lists it; localStorage holds no request content.
  await expect(page.getByTestId('history')).toContainText('/auth/login');
  const stored = await page.evaluate(() => JSON.stringify(localStorage));
  expect(stored).not.toContain('s3cret');
  expect(stored).not.toContain('qa@example.com');
});

test('generate cURL keeps secrets as variables; environments show secrets as set', async ({
  page,
}) => {
  await openPage(page);
  await openLogin(page);
  await page.getByRole('button', { name: 'cURL' }).click();
  const out = page.getByTestId('curl-output');
  await expect(out).toContainText(`${base}/api/v1/auth/login`);
  await expect(out).toContainText('{{testPassword}}');
  await page.keyboard.press('Escape');

  await collection(page)
    .getByRole('button', { name: `Environments of ${name}` })
    .click();
  await page.getByRole('button', { name: 'Staging' }).click();
  const secret = page.getByLabel('Variable value 3');
  await expect(secret).toHaveValue('');
  await expect(secret).toHaveAttribute('placeholder', /Keychain/);
  await page.keyboard.press('Escape');
});

test('cURL import → send → save into the collection; tabs survive a reload', async ({ page }) => {
  await openPage(page);
  await page.getByRole('button', { name: 'Import' }).first().click();
  await page.getByRole('radio', { name: 'cURL' }).click();
  await page
    .getByLabel('cURL command')
    .fill(`curl '${base}/things?x=1' -H 'X-Test: yes' --data-raw '{"a":1}'`);
  await page.getByRole('button', { name: 'Open as new request' }).click();
  await expect(page.getByLabel('Method', { exact: true })).toHaveValue('POST');
  await page.getByTestId('send').click();
  await expect(page.getByTestId('resp-status')).toHaveText('200 OK');
  await expect(page.getByTestId('response-panel')).toContainText('"x-test": "yes"');

  await page.getByRole('button', { name: 'Save' }).first().click();
  const dlg = page.getByRole('dialog');
  await dlg.getByLabel('Request name').fill('Create thing');
  await dlg.getByLabel('Collection').selectOption({ label: name });
  await dlg.getByRole('button', { name: 'Save' }).click();
  await expect(collection(page).getByRole('treeitem', { name: /Create thing/ })).toBeVisible();

  await page.reload();
  await expect(page.getByRole('tab', { name: /Create thing/ })).toBeVisible();
  await expect(page.getByLabel('URL', { exact: true })).toHaveValue(`${base}/things?x=1`);
});

test('HTML responses render in a sandboxed iframe without scripts', async ({ page }) => {
  await openPage(page);
  await page.getByRole('button', { name: 'New request' }).first().click();
  await page.getByLabel('URL', { exact: true }).fill(`${base}/page`);
  await page.getByTestId('send').click();
  const frame = page.locator('iframe[title="HTML preview"]');
  await expect(frame).toHaveAttribute('sandbox', '');
  await expect(frame.contentFrame().locator('#t')).toHaveText('Hello preview');
  expect(
    await frame
      .contentFrame()
      .locator('html')
      .evaluate(() => document.title),
  ).not.toBe('pwned');
});

test('import OpenAPI from a URL, fill the token, send; delete asks first', async ({
  page,
}, info) => {
  const title = `Acme API ${info.project.name}`;
  await openPage(page);
  await page.getByRole('button', { name: 'Import' }).first().click();
  await page.getByRole('radio', { name: 'OpenAPI' }).click();
  await page.getByLabel('OpenAPI URL').fill(`${base}/api-json?t=${encodeURIComponent(title)}`);
  await page.getByRole('dialog').getByRole('button', { name: 'Import', exact: true }).click();
  const col = page.getByTestId(`collection-${title}`);
  await expect(col).toBeVisible();
  await col.getByRole('treeitem', { name: /Acme Orders/ }).click();
  await col.getByRole('treeitem', { name: /getCase/ }).click();
  await expect(page.getByLabel('URL', { exact: true })).toHaveValue('{{baseUrl}}/orders/find/case');
  // Its only environment is picked by itself.
  await expect(page.getByLabel('Environment', { exact: true })).toHaveValue('local');
  // With none picked, {{baseUrl}} has no value: say so instead of a DNS error.
  await page.getByLabel('Environment', { exact: true }).selectOption('');
  await page.getByTestId('send').click();
  await expect(page.getByTestId('response-panel')).toContainText('no environment is selected');
  await page.getByLabel('Environment', { exact: true }).selectOption('local');

  // Editing the JSON body: a visible (theme-coloured, blinking) cursor and a focus ring.
  await page
    .getByRole('tab', { name: 'Body' })
    .or(page.getByText('Body', { exact: true }))
    .first()
    .click();
  const body = page.getByLabel('Request body');
  await body.click();
  const editor = page.locator('.cm-editor.cm-focused');
  await expect(editor).toHaveCSS('outline-style', 'solid');
  const caret = editor.locator('.cm-cursor').first();
  await expect(caret).toBeAttached();
  const color = await caret.evaluate((e) => getComputedStyle(e).borderLeftColor);
  const text = await page.evaluate(() => getComputedStyle(document.body).color);
  expect(color).toBe(text); // same colour as the text, never black-on-dark
  expect(color).not.toBe('rgb(0, 0, 0)');

  // The {} button beside the environment opens it on that environment: paste the token.
  await page.getByRole('button', { name: 'Edit environment' }).click();
  const dlg = page.getByRole('dialog');
  await expect(dlg.getByLabel('Environment name')).toHaveValue('local');
  await expect(dlg.getByLabel('Variable value 1')).toHaveValue(base);
  await dlg.getByLabel('Variable value 2').fill('tok-E2E-SECRET-1234');
  await dlg.getByRole('button', { name: 'Save' }).click();
  await page.keyboard.press('Escape');

  await page.getByTestId('send').click();
  await expect(page.getByTestId('resp-status')).toHaveText('200 OK');
  const resp = page.getByTestId('response-panel');
  await expect(resp).toContainText('/orders/find/case');
  await expect(resp).toContainText('Bearer ••••••');
  await expect(resp).not.toContainText('tok-E2E-SECRET');

  // Deleting a request asks in-app first; Cancel keeps it.
  const invoice = col.getByRole('treeitem', { name: /getInvoice/ });
  await invoice.hover();
  await col.getByRole('button', { name: /Delete POST getInvoice/ }).click();
  const confirm = page.getByTestId('confirm');
  await expect(confirm).toContainText('Delete');
  await confirm.getByRole('button', { name: 'Cancel' }).click();
  await expect(invoice).toBeVisible();
  await invoice.hover();
  await col.getByRole('button', { name: /Delete POST getInvoice/ }).click();
  await confirm.getByRole('button', { name: 'Delete' }).click();
  await expect(invoice).toHaveCount(0);

  // Deleting the collection: DevHub made it, so "also delete files" is offered.
  await col.getByRole('button', { name: `Delete collection ${title}` }).click();
  await expect(confirm.getByLabel('Delete the files too (move to Trash)')).toBeVisible();
  await confirm.getByRole('button', { name: 'Delete' }).click();
  await expect(col).toHaveCount(0);
});

test('search requests across collections: like-text, keyboard, and fast on 3,000', async ({
  page,
}, info) => {
  const title = `Bulk API ${info.project.name}`;
  await openPage(page);
  await page.getByRole('button', { name: 'Import' }).first().click();
  await page.getByRole('radio', { name: 'OpenAPI' }).click();
  await page
    .getByLabel('OpenAPI URL')
    .fill(`${base}/api-json?t=${encodeURIComponent(title)}&n=3000`);
  await page.getByRole('dialog').getByRole('button', { name: 'Import', exact: true }).click();
  const col = page.getByTestId(`collection-${title}`);
  const t0 = Date.now();
  // Writing 3,000 request files takes a few seconds.
  await expect(col).toBeVisible({ timeout: 60_000 });
  console.log(`import of 3,002 requests: ${Date.now() - t0} ms`);

  const box = page.getByLabel('Search requests');
  // Like-text, any case, every word; the folder name and the URL count too.
  await box.fill('LOGIN');
  await expect(collection(page).locator('.search-hit').first()).toContainText('Login');
  await expect(col).toContainText(`Nothing found in ${title}`);
  await box.fill('find/case');
  await expect(col.locator('.search-hit')).toHaveCount(1);
  await expect(col.locator('.search-hit mark').first()).toHaveText(/find\/case/i);

  // Keyboard: ArrowDown to the first hit, Enter opens it; Escape clears the search.
  await box.press('ArrowDown');
  await page.keyboard.press('Enter');
  await expect(page.getByLabel('URL', { exact: true })).toHaveValue('{{baseUrl}}/orders/find/case');
  await box.press('Escape');
  await expect(box).toHaveValue('');
  await expect(col.locator('.search-hit')).toHaveCount(0);

  // 3,002 requests: each keystroke updates the list quickly, without long main-thread stalls.
  await page.evaluate(() => {
    (window as unknown as { __long: number[] }).__long = [];
    new PerformanceObserver((l) =>
      l
        .getEntries()
        .forEach((e) => (window as unknown as { __long: number[] }).__long.push(e.duration)),
    ).observe({ type: 'longtask', buffered: false });
  });
  await box.click();
  const times: number[] = [];
  const expected = [3000, 1111, 111, 11, 1];
  for (const [i, part] of ['item', '1', '9', '9', '9'].entries()) {
    const t = Date.now();
    await box.press(part === 'item' ? 'i' : part);
    if (part === 'item') {
      await box.pressSequentially('tem');
    }
    const n = Math.min(expected[i]!, 200);
    await expect(col.locator('.search-hit')).toHaveCount(n);
    times.push(Date.now() - t);
  }
  await box.fill('item1');
  await expect(col).toContainText('Showing 200 of 1111');
  await box.fill('item2999');
  await expect(col.locator('.search-hit')).toHaveCount(1);
  const long = await page.evaluate(() => (window as unknown as { __long: number[] }).__long);
  console.log(
    `search: per step ${times.join(', ')} ms · long tasks ${long.map(Math.round).join(', ') || 'none'}`,
  );
  // Budget: a result list within 300 ms of a keystroke (incl. Playwright overhead), no task > 200 ms.
  expect(Math.max(...times.slice(1))).toBeLessThan(300);
  expect(Math.max(0, ...long)).toBeLessThan(200);

  await box.fill('');
  await col.getByRole('button', { name: `Delete collection ${title}` }).click();
  const confirm = page.getByTestId('confirm');
  // Only off the list: the test files stay in the test server's temp folder (no Trash).
  await confirm.getByRole('button', { name: 'Delete' }).click();
  await expect(col).toHaveCount(0);
});

test('a new folder is named in the app', async ({ page }) => {
  await openPage(page);
  await collection(page).hover();
  await page.getByRole('button', { name: `New folder in ${name}` }).click();
  const box = page.getByTestId('confirm');
  const create = box.getByRole('button', { name: 'Create' });
  await expect(create).toBeDisabled();
  await box.getByLabel('New folder name').fill('Payments');
  await box.getByLabel('New folder name').press('Enter');
  await expect(box).toBeHidden();
  await expect(page.getByText('Payments', { exact: true })).toBeVisible();
});
