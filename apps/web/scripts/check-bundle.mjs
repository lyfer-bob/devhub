// Performance budget: JS loaded at startup must stay under 300 KB gzip (CLAUDE.md).
// Counts the entry script and every modulepreload in dist/index.html; lazy page chunks are excluded.
import { readFileSync } from 'node:fs';
import { gzipSync } from 'node:zlib';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const BUDGET_KB = 300;
const dist = join(dirname(fileURLToPath(import.meta.url)), '..', 'dist');
const html = readFileSync(join(dist, 'index.html'), 'utf8');
const files = new Set();
for (const m of html.matchAll(/<script[^>]+src="([^"]+\.js)"/g)) files.add(m[1]);
for (const m of html.matchAll(/<link[^>]+rel="modulepreload"[^>]+href="([^"]+\.js)"/g))
  files.add(m[1]);

let total = 0;
for (const f of files) {
  const size = gzipSync(readFileSync(join(dist, f.replace(/^\//, '')))).length;
  total += size;
  console.log(`  ${(size / 1024).toFixed(1).padStart(7)} KB gzip  ${f}`);
}
const kb = total / 1024;
console.log(`initial JS: ${kb.toFixed(1)} KB gzip (budget ${BUDGET_KB} KB)`);
if (kb > BUDGET_KB) {
  console.error(`✗ over budget by ${(kb - BUDGET_KB).toFixed(1)} KB`);
  process.exit(1);
}

// The shipped build talks to the core over Tauri IPC only: no HTTP API client, no WebSocket,
// no session token handling (the dev/test path is compiled out; see src/lib/transport.ts).
if (!process.env.DEVHUB_BUILD_PERF) {
  const { readdirSync } = await import('node:fs');
  const banned = ['x-devhub-token', 'new WebSocket', 'devhub.v1', '/api/'];
  const assets = join(dist, 'assets');
  for (const f of readdirSync(assets).filter((n) => n.endsWith('.js'))) {
    const src = readFileSync(join(assets, f), 'utf8');
    for (const b of banned)
      if (src.includes(b)) {
        console.error(
          `✗ ${f} contains "${b}": the dev-only HTTP transport leaked into the app build`,
        );
        process.exit(1);
      }
  }
  console.log('IPC-only build: no HTTP / WebSocket transport in dist');
}
