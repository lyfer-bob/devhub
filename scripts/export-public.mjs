#!/usr/bin/env node
// Makes a publishable copy of the last commit with a brand-new git history (one commit), so
// nothing from the private history (old docs, names, tickets) goes public. Runs the secret
// check on the copy (tokens + your .private-terms) and stops if it finds anything.
// It never pushes: check the copy, then add a remote and push it yourself.
// Usage: node scripts/export-public.mjs [target-dir]   (default: ./public-export)
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const repo = resolve(import.meta.dirname, '..');
const target = resolve(process.argv[2] ?? join(repo, 'public-export'));
const run = (cmd, args, cwd = repo) =>
  execFileSync(cmd, args, { cwd, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] });

if (run('git', ['status', '--porcelain', '--untracked-files=no']).trim()) {
  console.error(
    'export-public: commit or stash your changes first (only the last commit is exported)',
  );
  process.exit(1);
}
if (!existsSync(join(repo, 'LICENSE'))) {
  console.error(
    'export-public: add a LICENSE file first (without one the code is not open source)',
  );
  process.exit(1);
}
if (existsSync(target) && readdirSync(target).length) {
  if (!existsSync(join(target, '.git', '.devhub-public-export'))) {
    console.error(`export-public: ${target} is not empty and was not made by this script`);
    process.exit(1);
  }
  rmSync(target, { recursive: true });
}
mkdirSync(join(target, '.git'), { recursive: true });
// Marks the folder as ours at once, so a failed run can be redone.
writeFileSync(join(target, '.git', '.devhub-public-export'), '');
// Only tracked files of HEAD: untracked folders (promo/, .env, .private-terms, DB) never come along.
const tar = execFileSync('git', ['archive', '--format=tar', 'HEAD'], {
  cwd: repo,
  maxBuffer: 1 << 30,
});
execFileSync('tar', ['-x', '-C', target], { input: tar });
const name = run('git', ['config', 'user.name']).trim();
run('git', ['init', '-q', '-b', 'main'], target);
run('git', ['add', '-A'], target);
execFileSync(
  'git',
  [
    '-c',
    `user.name=${name}`,
    '-c',
    'user.email=',
    'commit',
    '-q',
    '-m',
    'DevHub: initial public release',
  ],
  { cwd: target, stdio: 'inherit' },
);
try {
  execFileSync(
    'node',
    [
      join(repo, 'scripts/check-secrets.mjs'),
      '--history',
      '--terms',
      join(repo, '.private-terms'),
      target,
    ],
    {
      stdio: 'inherit',
    },
  );
} catch {
  console.error(
    `export-public: fix the problems above, commit, and run again (${target} is NOT ready)`,
  );
  process.exit(1);
}
console.log(`export-public: ready in ${target} (1 commit, not pushed)`);
