// node --test scripts/check-secrets.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { FORBIDDEN_FILES, findTokens } from './check-secrets.mjs';

// Built at run time so this file itself holds no token-shaped string.
const real = {
  notion: 'ntn_' + 'Q7w9Zk2LmPx4Rt8Yb6Nc1Vd3Hf5Js0Ga2Ke4Wu6Op',
  claude: 'sk-ant-api03-' + 'Zq8Lm2Np4Rt6Vx9Bc1Df3Gh5Jk7',
  github: 'ghp_' + 'Zq8Lm2Np4Rt6Vx9Bc1Df3Gh5Jk7Lm9Np2Q',
  telegram: '7351' + '264890:AA' + 'Gq8Lm2Np4Rt6Vx9Bc1Df3Gh5Jk7Lm9Np',
  jwt: 'eyJ' + 'hbGciOiJIUzI1NiJ9.eyJ' + 'zdWIiOiJ1c2VyLTQyIn0.Zq8Lm2Np4Rt6Vx9Bc1Df3',
};

test('real-looking tokens are found, test fakes are not', () => {
  for (const [k, v] of Object.entries(real)) assert.equal(findTokens(`x = "${v}"`).length, 1, k);
  for (const fake of [
    '123456789:AAFakeTokenForDevHubTestsOnly0000000',
    'sk-ant-api03-SECURITYsuiteKEY000000000000',
    'ghp_0123456789abcdefghijABCDEFGHIJ',
  ])
    assert.deepEqual(findTokens(fake), [], fake);
});

test('files that must never be committed', () => {
  for (const f of [
    '.env',
    'apps/x/.env.local',
    'devhub.db',
    'a/b.sqlite-wal',
    'key.pem',
    '.private-terms',
    'secrets.json',
  ])
    assert.ok(
      FORBIDDEN_FILES.some((re) => re.test(f)),
      f,
    );
  for (const f of ['.env.example', 'src/envfile.rs', 'docs/SECURITY.md', 'secrets.rs'])
    assert.ok(!FORBIDDEN_FILES.some((re) => re.test(f)), f);
});

test('end to end: a repo with a token, a .env and a private term fails; history is scanned', () => {
  const dir = mkdtempSync(join(tmpdir(), 'devhub-secrets-'));
  const git = (...a) =>
    execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@e.st', ...a], { cwd: dir });
  const check = (...a) => {
    try {
      execFileSync('node', [join(import.meta.dirname, 'check-secrets.mjs'), ...a, dir], {
        stdio: 'pipe',
      });
      return '';
    } catch (e) {
      return String(e.stderr);
    }
  };
  try {
    git('init', '-q');
    writeFileSync(join(dir, 'a.txt'), `token=${real.notion}\n`);
    git('add', '.');
    git('commit', '-qm', 'oops');
    writeFileSync(join(dir, 'a.txt'), 'clean\nAcme Corp\n');
    writeFileSync(join(dir, '.env'), 'X=1\n');
    git('add', '-f', '.');
    git('commit', '-qm', 'fix');
    writeFileSync(join(dir, 'terms'), '# private\nacme corp\n');
    // A private log marked export-ignore never goes public, so it is not checked.
    writeFileSync(join(dir, 'log.md'), 'met Acme Corp\n');
    writeFileSync(join(dir, '.gitattributes'), 'log.md export-ignore\n');
    git('add', 'log.md', '.gitattributes');
    git('commit', '-qm', 'log');
    const out = check('--terms', join(dir, 'terms'));
    assert.match(out, /\.env: this kind of file/);
    assert.match(out, /a\.txt: private term "Acme Corp"/);
    assert.doesNotMatch(out, /log\.md/);
    assert.doesNotMatch(out, /Notion token/); // only in history so far
    const hist = check('--history', '--terms', join(dir, 'terms'));
    assert.match(hist, /looks like a real Notion token: ntn_Q7…/);
    assert.ok(!hist.includes(real.notion), 'the full token is never printed');
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
