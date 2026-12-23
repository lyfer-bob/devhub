import { expect, test as setup } from '@playwright/test';
import { E2E_TOKEN } from '../playwright.config';

// Each browser has a fresh server. Vite answers before the core does when the core was just
// compiled: wait for the core once, so no spec has to.
setup('core is up', async ({ request }) => {
  await expect(async () => {
    const res = await request.get('/api/settings', { headers: { 'x-devhub-token': E2E_TOKEN } });
    expect(res.ok()).toBe(true);
  }).toPass({ timeout: 20_000 });
});
