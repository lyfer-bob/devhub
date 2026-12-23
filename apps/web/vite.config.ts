import { defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';
// Same defaults as scripts/dev.mjs.
const DEFAULT_SERVER_PORT = 4317;
const DEFAULT_WEB_DEV_PORT = 5173;

const serverPort = Number(process.env.DEVHUB_PORT ?? DEFAULT_SERVER_PORT);
const target = `http://127.0.0.1:${serverPort}`;

export default defineConfig({
  plugins: [react(), tailwindcss()],
  // E2E runs one dev server per browser; separate dep caches stop one re-optimising (and
  // reloading the page) under the other.
  ...(process.env.DEVHUB_VITE_CACHE ? { cacheDir: process.env.DEVHUB_VITE_CACHE } : {}),
  server: {
    host: '127.0.0.1',
    port: Number(process.env.DEVHUB_WEB_PORT ?? DEFAULT_WEB_DEV_PORT),
    strictPort: true,
    // Same-origin in the browser; Vite forwards to the local server (which still checks token + Origin).
    proxy: {
      '/api/': { target, changeOrigin: true },
      '/ws': { target, changeOrigin: true, ws: true },
    },
  },
  build: {
    target: 'es2022',
    sourcemap: false,
    assetsInlineLimit: 0,
  },
  test: {
    environment: 'jsdom',
    include: ['src/**/*.test.{ts,tsx}'],
  },
});
