// `pnpm dev` (DEV/TEST ONLY, used by Playwright): start the Rust core over HTTP
// (crates/devhub-testserver) and the Vite dev server with one shared session token, plus the fake
// services for E2E. The desktop app does not use any of this (it talks to the core over IPC).
//
// Flags: --no-open (don't open a browser)
// Env:   DEVHUB_PORT (server, default 4317), DEVHUB_WEB_PORT (web, default 5173),
//        DEVHUB_WEB_DIST (serve that built UI from the test server instead of Vite: perf suite),
//        DEVHUB_DATA_DIR, DEVHUB_KEYCHAIN_SERVICE, DEVHUB_SESSION_TOKEN (tests only)
import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { fileURLToPath } from 'node:url';

const serverPort = Number(process.env.DEVHUB_PORT ?? 4317);
const webPort = Number(process.env.DEVHUB_WEB_PORT ?? 5173);
const token = process.env.DEVHUB_SESSION_TOKEN ?? randomBytes(32).toString('base64url');
const noOpen = process.argv.includes('--no-open');
const webOrigins = [`http://127.0.0.1:${webPort}`, `http://localhost:${webPort}`].join(',');

const env = {
  ...process.env,
  DEVHUB_PORT: String(serverPort),
  DEVHUB_WEB_PORT: String(webPort),
  DEVHUB_SESSION_TOKEN: token,
  DEVHUB_ALLOWED_ORIGINS: webOrigins,
  FORCE_COLOR: '1',
};

const pnpm = process.platform === 'win32' ? 'pnpm.cmd' : 'pnpm';
const children = [];
function run(name, args, extra = {}) {
  return watch(
    name,
    spawn(pnpm, args, {
      env: { ...env, ...extra },
      stdio: ['ignore', 'pipe', 'pipe'],
      shell: process.platform === 'win32',
    }),
  );
}
function runBin(name, file, extra = {}) {
  return watch(
    name,
    spawn(file, [], { env: { ...env, ...extra }, stdio: ['ignore', 'pipe', 'pipe'] }),
  );
}
function watch(name, child) {
  const prefix = (line) => `[${name}] ${line}`;
  for (const stream of [child.stdout, child.stderr]) {
    let buf = '';
    stream.on('data', (d) => {
      buf += d;
      const lines = buf.split('\n');
      buf = lines.pop() ?? '';
      for (const l of lines) if (l.trim()) console.log(prefix(l));
    });
  }
  child.on('exit', (code) => {
    console.log(prefix(`exited with code ${code}`));
    shutdown(code ?? 1);
  });
  children.push(child);
  return child;
}

let stopping = false;
function shutdown(code = 0) {
  if (stopping) return;
  stopping = true;
  for (const c of children) if (!c.killed) c.kill('SIGTERM');
  setTimeout(() => process.exit(code), 300);
}
process.on('SIGINT', () => shutdown(0));
process.on('SIGTERM', () => shutdown(0));

const cargo = process.platform === 'win32' ? 'cargo.exe' : 'cargo';
const { execFileSync } = await import('node:child_process');
execFileSync(cargo, ['build', '-q', '-p', 'devhub-testserver'], {
  stdio: 'inherit',
  cwd: new URL('..', import.meta.url),
});
// E2E (fake services on): fake Notion / Google / GitHub / Telegram over HTTP (packages/fakes).
const fakes = process.env.DEVHUB_FAKES === '1';
const fakesPort = serverPort + 2000;
const fakesEnv = fakes ? { DEVHUB_FAKES_URL: `http://127.0.0.1:${fakesPort}` } : {};
// E2E only: the (fake) tokens live in a file in the scratch data folder, so a test run never
// touches the real keychain or prompts for it.
if (process.env.DEVHUB_E2E === '1' && process.env.DEVHUB_DATA_DIR)
  fakesEnv.DEVHUB_TEST_SECRETS_FILE = `${process.env.DEVHUB_DATA_DIR}/test-secrets.json`;
if (fakes)
  run('fakes', ['--filter', '@devhub/fakes', 'start'], {
    DEVHUB_FAKES_PORT: String(fakesPort),
  });
const exe = process.platform === 'win32' ? '.exe' : '';
const root = new URL('..', import.meta.url).pathname;
runBin('core', `${root}target/debug/devhub-testserver${exe}`, {
  // The Claude sidecar runs from source in dev (tsx); the app bundles it.
  DEVHUB_CLAUDE_SIDECAR_DIR: fileURLToPath(new URL('../apps/sidecar', import.meta.url)),
  ...fakesEnv,
});
// E2E runs alongside a developer's own `pnpm dev`; Vite 8 locks one dev server per project.
const staticWeb = !!process.env.DEVHUB_WEB_DIST;
const webArgs = process.env.DEVHUB_E2E === '1' ? ['--bypass-lock'] : [];
if (!staticWeb) run('web', ['--filter', '@devhub/web', 'dev', ...webArgs]);
const appPort = staticWeb ? serverPort : webPort;

async function waitFor(url, ms = 30_000) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    try {
      await fetch(url);
      return true;
    } catch {
      await new Promise((r) => setTimeout(r, 250));
    }
  }
  return false;
}

const url = `http://127.0.0.1:${appPort}/#token=${token}`;
if (
  (!fakes || (await waitFor(`http://127.0.0.1:${fakesPort}/`))) &&
  (await waitFor(`http://127.0.0.1:${serverPort}/`)) &&
  (await waitFor(`http://127.0.0.1:${appPort}/`))
) {
  console.log(`\n  DevHub ready → ${url}\n`);
  if (!noOpen) {
    const opener =
      process.platform === 'darwin'
        ? 'open'
        : process.platform === 'win32'
          ? 'explorer'
          : 'xdg-open';
    spawn(opener, [url], { stdio: 'ignore', detached: true }).unref();
  }
} else {
  console.error('DevHub did not start in time');
  shutdown(1);
}
