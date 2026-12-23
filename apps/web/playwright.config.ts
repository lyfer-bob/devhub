import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { defineConfig, devices } from '@playwright/test';

// Isolated ports, data folders and keychain services so E2E never touches a running DevHub
// or real secrets. Each browser gets its own server: the specs are stateful (Notion mapping,
// fake Notion pages, keychain) and must start fresh in both.
export const E2E_TOKEN = 'e2e-session-token-0123456789abcdefghijklmnop';

// E2E_BROWSER=chromium|webkit runs one of them, so two runs can go side by side.
const ONLY = process.env.E2E_BROWSER;
const BROWSERS = [
  { name: 'chromium', device: devices['Desktop Chrome'], server: 4417, web: 5273 },
  { name: 'webkit', device: devices['Desktop Safari'], server: 4418, web: 5274 },
].filter((b) => !ONLY || b.name === ONLY);

// What "Choose folder…" answers in the tests: a small git repo made by git.spec.ts.
export const pickedFolder = (browser: string) =>
  join(tmpdir(), `devhub-e2e-folder-${browser}`, 'picked');

/** The current sprint began on Monday of last week, whatever day the tests run (a sprint's first
 *  day is its Break Down day and has no points yet). */
export function sprintSinceLastWeek() {
  const d = new Date();
  d.setDate(d.getDate() - ((d.getDay() + 6) % 7) - 7);
  const two = (n: number) => String(n).padStart(2, '0');
  return {
    sprintAnchor: `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`,
    sprintAnchorNumber: 25,
  };
}

/** The fake services' own address (scripts/dev.mjs: the server's port + 2000), to change them. */
export const fakesUrl = (browser: string) =>
  `http://127.0.0.1:${(BROWSERS.find((b) => b.name === browser)?.server ?? 0) + 2000}`;

export default defineConfig({
  testDir: './e2e',
  // Each run empties its folder when it starts.
  outputDir: ONLY ? `test-results/${ONLY}` : 'test-results',
  fullyParallel: false,
  workers: 1,
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? 'github' : 'list',
  use: { trace: 'retain-on-failure' },
  projects: BROWSERS.flatMap((b) => [
    {
      name: `setup-${b.name}`,
      testMatch: /global\.setup\.ts/,
      use: { baseURL: `http://127.0.0.1:${b.web}` },
    },
    {
      name: b.name,
      dependencies: [`setup-${b.name}`],
      use: { ...b.device, baseURL: `http://127.0.0.1:${b.web}` },
    },
  ]),
  webServer: BROWSERS.map((b) => ({
    command: 'node ../../scripts/dev.mjs --no-open',
    url: `http://127.0.0.1:${b.web}/`,
    reuseExistingServer: false,
    timeout: 240_000,
    env: {
      DEVHUB_PORT: String(b.server),
      DEVHUB_WEB_PORT: String(b.web),
      DEVHUB_SESSION_TOKEN: E2E_TOKEN,
      DEVHUB_FAKE_FOLDER: pickedFolder(b.name),
      DEVHUB_DATA_DIR: mkdtempSync(join(tmpdir(), `devhub-e2e-${b.name}-`)),
      DEVHUB_KEYCHAIN_SERVICE: `dev.devhub.app.e2e.${b.name}`,
      DEVHUB_E2E: '1',
      DEVHUB_VITE_CACHE: `node_modules/.vite-e2e-${b.name}`,
      DEVHUB_CLAUDE_FAKE: '1',
      // Fake Notion / Google / GitHub / Telegram (packages/fakes).
      DEVHUB_FAKES: '1',
    },
  })),
});
