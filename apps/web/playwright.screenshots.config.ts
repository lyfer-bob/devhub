import { mkdtempSync } from 'node:fs';
import { defineConfig, devices } from '@playwright/test';
import { E2E_TOKEN } from './playwright.config';

// `pnpm screenshots`: fills every page with the fake services (packages/fakes, the fake Claude
// SDK) and saves the README screenshots to docs/screenshots/. Nothing real is used: its own data
// folder, its own keychain service, and the fakes accept only test tokens.
const SERVER = 4419;
const WEB = 5275;
/** The fake services (scripts/dev.mjs: the server's port + 2000). */
export const SCREENSHOT_FAKES = `http://127.0.0.1:${SERVER + 2000}`;

/** Today, on a weekend the Friday before: a Saturday has an empty timesheet to show. */
export const SCREENSHOT_DAY = (() => {
  const d = new Date();
  d.setDate(d.getDate() - ({ 6: 1, 0: 2 }[d.getDay()] ?? 0));
  const two = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
})();

export default defineConfig({
  testDir: './e2e',
  testMatch: 'screenshots.spec.ts',
  workers: 1,
  timeout: 240_000,
  reporter: 'list',
  use: {
    ...devices['Desktop Chrome'],
    baseURL: `http://127.0.0.1:${WEB}`,
    viewport: { width: 1440, height: 900 },
    deviceScaleFactor: 2,
    colorScheme: 'dark',
  },
  webServer: {
    command: 'node ../../scripts/dev.mjs --no-open',
    url: `http://127.0.0.1:${WEB}/`,
    reuseExistingServer: false,
    timeout: 240_000,
    env: {
      DEVHUB_PORT: String(SERVER),
      DEVHUB_WEB_PORT: String(WEB),
      DEVHUB_SESSION_TOKEN: E2E_TOKEN,
      // Under /tmp so the path shown on the Connections page is short and machine-neutral.
      DEVHUB_DATA_DIR: mkdtempSync('/tmp/devhub-screens-'),
      DEVHUB_KEYCHAIN_SERVICE: 'dev.devhub.app.screens',
      DEVHUB_E2E: '1',
      DEVHUB_VITE_CACHE: 'node_modules/.vite-screens',
      DEVHUB_CLAUDE_FAKE: '1',
      DEVHUB_FAKES: '1',
      DEVHUB_TODAY: SCREENSHOT_DAY,
    },
  },
});
