// Builds the Claude sidecar for the desktop app.
//   node scripts/bundle.mjs          → dist/claude.cjs                     one JS file for plain Node
//   node scripts/bundle.mjs --sea    → also dist/devhub-claude-<target-triple>[.exe]  single executable
// The binary name carries the Rust target triple because Tauri's `externalBin` expects that.
import { build } from 'esbuild';
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const dist = join(root, 'dist');
const require = createRequire(join(root, 'package.json'));
const sea = process.argv.includes('--sea');

const TRIPLES = {
  'darwin-arm64': 'aarch64-apple-darwin',
  'darwin-x64': 'x86_64-apple-darwin',
  'win32-x64': 'x86_64-pc-windows-msvc',
  'win32-arm64': 'aarch64-pc-windows-msvc',
  'linux-x64': 'x86_64-unknown-linux-gnu',
  'linux-arm64': 'aarch64-unknown-linux-gnu',
};
const platformKey = `${process.platform}-${process.arch}`;
const triple = TRIPLES[platformKey];
if (!triple) throw new Error(`Unsupported platform ${platformKey}`);

rmSync(dist, { recursive: true, force: true });
mkdirSync(dist, { recursive: true });

// 1. Bundle to one CommonJS file (Node SEA needs CJS).
await build({
  entryPoints: [join(root, 'src/main.ts')],
  outfile: join(dist, 'claude.cjs'),
  bundle: true,
  platform: 'node',
  format: 'cjs',
  target: 'node24',
  minify: true,
  legalComments: 'none',
  // ESM dependencies (the Agent SDK) read import.meta.url, which a CJS bundle does not have.
  define: { 'import.meta.url': '__devhubImportMetaUrl' },
  banner: { js: "var __devhubImportMetaUrl=require('node:url').pathToFileURL(__filename).href;" },
  // The scripted fake SDK is for tests only; never ship it.
  plugins: [
    {
      name: 'no-fake-sdk',
      setup(b) {
        b.onResolve({ filter: /fake-sdk$/ }, () => ({ path: 'fake-sdk', namespace: 'stub' }));
        b.onLoad({ filter: /.*/, namespace: 'stub' }, () => ({
          contents:
            "exports.createFakeSdk = () => { throw new Error('fake SDK is not bundled'); };",
          loader: 'js',
        }));
      },
    },
  ],
  logLevel: 'warning',
});
console.log(
  `bundle: dist/claude.cjs (${(statSync(join(dist, 'claude.cjs')).size / 1024).toFixed(0)} KB)`,
);

if (sea) {
  // 3. Node single executable application.
  const blob = join(dist, 'sea-prep.blob');
  const cfg = join(dist, 'sea-config.json');
  writeFileSync(
    cfg,
    JSON.stringify({
      main: join(dist, 'claude.cjs'),
      output: blob,
      disableExperimentalSEAWarning: true,
      useCodeCache: true,
    }),
  );
  execFileSync(process.execPath, ['--experimental-sea-config', cfg], { stdio: 'inherit' });

  const exe = join(dist, `devhub-claude-${triple}${process.platform === 'win32' ? '.exe' : ''}`);
  copyFileSync(process.execPath, exe);
  if (process.platform === 'darwin') execFileSync('codesign', ['--remove-signature', exe]);
  const postject = join(dirname(require.resolve('postject/package.json')), 'dist/cli.js');
  const args = [
    postject,
    exe,
    'NODE_SEA_BLOB',
    blob,
    '--sentinel-fuse',
    'NODE_SEA_FUSE_fce680ab2cc467b6e072b8b5df1996b2',
  ];
  if (process.platform === 'darwin') args.push('--macho-segment-name', 'NODE_SEA');
  execFileSync(process.execPath, args, { stdio: 'inherit' });
  // Ad-hoc signature so macOS will run it (the app stays unsigned by choice).
  if (process.platform === 'darwin') execFileSync('codesign', ['--sign', '-', exe]);
  console.log(`sea: ${exe} (${(statSync(exe).size / 1024 / 1024).toFixed(1)} MB)`);
}
