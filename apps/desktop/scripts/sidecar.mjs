// Builds what the desktop bundle needs from the rest of the monorepo:
//   1. apps/web/dist                      (the UI, bundled into the app)
//   2. the Claude sidecar as a Node single executable (`devhub-claude`), copied to
//      src-tauri/binaries/ with the target-triple suffix Tauri's `externalBin` expects.
// The SEA must be built on each target OS (no cross-build), so CI runs this per platform.
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..', '..', '..');
const pnpm = process.platform === 'win32' ? 'pnpm.cmd' : 'pnpm';
const run = (...args) =>
  execFileSync(pnpm, args, { cwd: root, stdio: 'inherit', shell: process.platform === 'win32' });

run('--filter', '@devhub/web', 'build');
run('--filter', '@devhub/sidecar', 'build:sea');

const from = join(root, 'apps', 'sidecar', 'dist');
const to = join(here, '..', 'src-tauri', 'binaries');
mkdirSync(to, { recursive: true });
const bins = readdirSync(from).filter((f) => f.startsWith('devhub-claude-'));
if (!bins.length) throw new Error('no devhub-claude-<triple> binary was built');
for (const f of bins) copyFileSync(join(from, f), join(to, f));
console.log(`sidecar: ${bins.join(', ')} → src-tauri/binaries/`);
