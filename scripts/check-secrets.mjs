#!/usr/bin/env node
// Fails when the repo holds something that must not be published:
//   - a file that should never be committed (.env, databases, keys, keychain dumps)
//   - a value shaped like a real token (Notion, Claude, GitHub, Telegram, Google, AWS, Slack,
//     JWT, private keys), unless it is an obvious test fake
//   - any word from `.private-terms` (yours only, git-ignored: company, product and people
//     names, one per line), case-insensitive
// Usage: node scripts/check-secrets.mjs [--history] [--terms file] [dir]
//   --history  also scan every commit (slower); use before publishing an old repo.
//   --terms    private-terms file to use (default: <dir>/.private-terms)
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

export const FORBIDDEN_FILES = [
  /(^|\/)\.env(\.(?!example$)[^/]*)?$/,
  /\.(db|sqlite|sqlite3|db-wal|db-shm|sqlite-wal|sqlite-shm)$/,
  /\.(pem|key|p12|pfx|keychain|keychain-db|jks|mobileprovision)$/,
  /(^|\/)id_(rsa|ed25519|ecdsa)$/,
  /(^|\/)(credentials|secrets?)\.(json|ya?ml|toml)$/,
  /(^|\/)\.private-terms$/,
];

export const TOKEN_PATTERNS = [
  ['Notion token', /\b(ntn_[A-Za-z0-9]{30,}|secret_[A-Za-z0-9]{40,})/g],
  ['Anthropic key', /\bsk-ant-[A-Za-z0-9_-]{20,}/g],
  ['GitHub token', /\b(gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,})/g],
  ['Telegram bot token', /\b[0-9]{8,10}:AA[A-Za-z0-9_-]{30,}/g],
  ['Google client secret', /\bGOCSPX-[A-Za-z0-9_-]{20,}/g],
  ['Google access/refresh token', /\b(ya29\.[A-Za-z0-9_-]{30,}|1\/\/0[A-Za-z0-9_-]{30,})/g],
  ['Google API key', /\bAIza[0-9A-Za-z_-]{35}\b/g],
  ['AWS key', /\b(AKIA|ASIA)[0-9A-Z]{16}\b/g],
  ['Slack token', /\bxox[abprs]-[A-Za-z0-9-]{20,}/g],
  ['JWT', /\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}/g],
  ['Private key', /-----BEGIN (RSA |EC |OPENSSH |DSA |)PRIVATE KEY-----\s*\n[A-Za-z0-9+/=]{40,}/g],
];

// Test fakes in this repo say so in the value itself. 123456789 is the bot id of the sample token
// in Telegram's own documentation.
export const isFake = (v) =>
  /^123456789:|fake|test|example|dummy|security|suite|abcdefgh|0123456789|x{6,}|0{8,}/i.test(v);

export function findTokens(text) {
  const hits = [];
  for (const [name, re] of TOKEN_PATTERNS) {
    for (const m of text.matchAll(re)) if (!isFake(m[0])) hits.push({ name, value: m[0] });
  }
  return hits;
}

function main() {
  const args = process.argv.slice(2);
  const history = args.includes('--history');
  const termsArg = args.includes('--terms') ? args[args.indexOf('--terms') + 1] : undefined;
  const root =
    args.find((a, i) => !a.startsWith('--') && args[i - 1] !== '--terms') ?? process.cwd();
  const git = (...a) => execFileSync('git', a, { cwd: root, encoding: 'utf8', maxBuffer: 1 << 30 });

  const mask = (v) => `${v.slice(0, 6)}…(${v.length} chars)`;
  const termsFile = termsArg ?? join(root, '.private-terms');
  const terms = existsSync(termsFile)
    ? readFileSync(termsFile, 'utf8')
        .split('\n')
        .map((l) => l.trim())
        .filter((l) => l && !l.startsWith('#'))
    : [];
  const termRe = terms.length
    ? new RegExp(terms.map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('|'), 'gi')
    : null;

  const problems = [];
  const scanText = (where, text) => {
    for (const h of findTokens(text))
      problems.push(`${where}: looks like a real ${h.name}: ${mask(h.value)}`);
    if (termRe)
      for (const m of text.matchAll(termRe)) problems.push(`${where}: private term "${m[0]}"`);
  };

  // Files marked export-ignore (.gitattributes) stay private and never go public.
  const all = git('ls-files', '-z').split('\0').filter(Boolean);
  const ignored = new Set(
    all.length
      ? execFileSync('git', ['check-attr', '-z', '--stdin', 'export-ignore'], {
          cwd: root,
          input: all.join('\0'),
          encoding: 'utf8',
        })
          .split('\0')
          .reduce((acc, v, i, arr) => (i % 3 === 2 && v === 'set' ? [...acc, arr[i - 2]] : acc), [])
      : [],
  );
  const files = all.filter((f) => !ignored.has(f));
  for (const f of files) {
    if (FORBIDDEN_FILES.some((re) => re.test(f)))
      problems.push(`${f}: this kind of file must never be committed`);
    const p = join(root, f);
    if (!existsSync(p) || statSync(p).size > 5_000_000) continue;
    const buf = readFileSync(p);
    if (buf.includes(0)) continue; // binary
    scanText(f, buf.toString('utf8'));
  }

  if (history) {
    // Every version of every file that ever existed, plus commit messages.
    const log = git('log', '--all', '-p', '--no-color', '--format=commit %H%n%B');
    let commit = '';
    for (const line of log.split('\n')) {
      if (line.startsWith('commit ')) commit = line.slice(7, 15);
      else if (/^\+\+\+ b\//.test(line) && FORBIDDEN_FILES.some((re) => re.test(line.slice(6))))
        problems.push(`history ${commit}: ${line.slice(6)} was committed`);
      else scanText(`history ${commit}`, line);
    }
  }

  const unique = [...new Set(problems)];
  if (unique.length) {
    console.error(`check-secrets: ${unique.length} problem(s)\n` + unique.slice(0, 200).join('\n'));
    process.exit(1);
  }
  console.log(
    `check-secrets: ok (${files.length} files${history ? ' + full history' : ''}${terms.length ? `, ${terms.length} private terms` : ''})`,
  );
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) main();
