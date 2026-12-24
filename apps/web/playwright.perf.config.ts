import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { defineConfig, devices } from '@playwright/test';
import { E2E_TOKEN } from './playwright.config';

// Performance budgets are measured against a production build (the `perf` mode keeps the dev-only
// HTTP transport) served by the dev-only test server, not the Vite dev server whose React dev
// build is several times slower.
const PORT = 4517;
const dataDir = mkdtempSync(join(tmpdir(), 'devhub-perf-'));

export default defineConfig({
  testDir: './e2e',
  testMatch: ['perf.spec.ts', 'find-perf.spec.ts', 'person-perf.spec.ts', 'tools-perf.spec.ts'],
  workers: 1,
  reporter: process.env.CI ? 'github' : 'list',
  use: { baseURL: `http://127.0.0.1:${PORT}`, trace: 'retain-on-failure' },
  projects: [
    { name: 'chromium', use: { ...devices['Desktop Chrome'] } },
    // The app runs in WebKit on macOS; painting highlights is where the two differ most.
    {
      name: 'webkit',
      testMatch: ['find-perf.spec.ts', 'person-perf.spec.ts', 'tools-perf.spec.ts'],
      use: { ...devices['Desktop Safari'] },
    },
  ],
  webServer: {
    command:
      (process.env.PERF_SKIP_BUILD ? '' : 'pnpm build:perf && ') +
      'node ../../scripts/dev.mjs --no-open',
    url: `http://127.0.0.1:${PORT}/`,
    reuseExistingServer: false,
    timeout: 180_000,
    env: {
      DEVHUB_PORT: String(PORT),
      DEVHUB_SESSION_TOKEN: E2E_TOKEN,
      DEVHUB_DATA_DIR: dataDir,
      DEVHUB_KEYCHAIN_SERVICE: 'dev.devhub.app.e2e',
      DEVHUB_PERF: '1',
      // Never the real Claude Code (nor its update).
      DEVHUB_CLAUDE_FAKE: '1',
      DEVHUB_E2E: '1',
      // Only the fake Notion is used (person-perf.spec.ts connects it).
      DEVHUB_FAKES: '1',
      DEVHUB_WEB_DIST: join(import.meta.dirname, 'dist-perf'),
    },
  },
});
