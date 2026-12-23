#!/usr/bin/env node
// Checks that a version is ready to publish. The rules are in docs/RELEASING.md.
//   always:         every file that carries the version says the same one, and the newest
//                   released section of CHANGELOG.md is that version; the demo, the docs and
//                   .env.example agree with the source (check-docs.mjs)
//   --release:      also a dated, non-empty CHANGELOG section on top (no "Unreleased"), a version
//                   higher than the previous one, nothing left uncommitted, no "OPEN:" note in
//                   docs/PROGRESS.md, and a review of this very source (docs/release-review.json)
//   --reviewed <a,b,…>: writes that review; name every part you looked through
//   --tag vX.Y.Z:   the tag being released is this version (implies --release)
//   --public <dir>: the public copy holds exactly the published files of this commit, and its
//                   files and whole history pass the secret scan (implies --release)
// Exits 1 and lists every problem. Never pipe it (`| tail` hides the exit code).
import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  docProblems,
  fingerprint,
  openNotes,
  REVIEW,
  REVIEW_FILE,
  reviewProblems,
} from './check-docs.mjs';

const CARGO = [
  'apps/desktop/src-tauri/Cargo.toml',
  'crates/devhub-core/Cargo.toml',
  'crates/devhub-testserver/Cargo.toml',
];
const JSON_FILES = ['apps/desktop/package.json', 'apps/desktop/src-tauri/tauri.conf.json'];
const CRATES = ['devhub', 'devhub-core', 'devhub-testserver'];

/** Every place that carries the version: [where, version or undefined]. `read(path)` → text. */
export function versions(read) {
  const lock = read('Cargo.lock');
  return [
    ...JSON_FILES.map((f) => [f, JSON.parse(read(f)).version]),
    ...CARGO.map((f) => [f, read(f).match(/^version = "([^"]+)"/m)?.[1]]),
    ...CRATES.map((c) => [
      `Cargo.lock (${c})`,
      lock.match(new RegExp(`name = "${c}"\\r?\\nversion = "([^"]+)"`))?.[1],
    ]),
    [
      'docs/demo.html (sidebar)',
      read('docs/demo.html').match(/<small[^>]*>v(\d+\.\d+\.\d+) · local</)?.[1],
    ],
    ['README.md (badge)', read('README.md').match(/badge\/version-(\d+\.\d+\.\d+)-/)?.[1]],
  ];
}

/** CHANGELOG sections, newest first: { title, version?, date?, items }. */
export function sections(changelog) {
  return changelog
    .split(/^## /m)
    .slice(1)
    .map((s) => {
      const title = s.split('\n')[0].trim();
      const m = title.match(/^(\d+\.\d+\.\d+)\b(?: — (\d{4}-\d{2}-\d{2})$)?/);
      return { title, version: m?.[1], date: m?.[2], items: (s.match(/^- /gm) ?? []).length };
    });
}

export function isHigher(a, b) {
  const [x, y] = [a, b].map((v) => v.split('.').map(Number));
  const i = x.findIndex((n, k) => n !== y[k]);
  return i >= 0 && x[i] > y[i];
}

export function findProblems(read, { release = false, tag } = {}) {
  const problems = [];
  const found = versions(read);
  const version = found[0][1];
  if (!/^\d+\.\d+\.\d+$/.test(version ?? '')) problems.push(`"${version}" is not X.Y.Z`);
  for (const [where, v] of found)
    if (v !== version) problems.push(`${where} says ${v ?? 'nothing'}, expected ${version}`);

  const log = sections(read('CHANGELOG.md'));
  const released = log.filter((s) => s.version);
  if (released[0]?.version !== version)
    problems.push(`CHANGELOG.md: newest version is ${released[0]?.version}, expected ${version}`);
  if (release) {
    const top = log[0];
    if (!top?.version) problems.push(`CHANGELOG.md: "${top?.title}" is still on top`);
    else if (!top.date) problems.push('CHANGELOG.md: the top section needs "X.Y.Z — YYYY-MM-DD"');
    if (!top?.items) problems.push('CHANGELOG.md: the top section lists no changes');
    if (released[1] && !isHigher(released[0].version, released[1].version))
      problems.push(`${released[0].version} is not higher than ${released[1].version}`);
  }
  if (tag && tag !== `v${version}`) problems.push(`tag ${tag} does not match version ${version}`);
  return { version, problems };
}

/** path → blob id of every file in the last commit. */
function tree(dir) {
  const out = execFileSync('git', ['ls-tree', '-r', '-z', 'HEAD'], {
    cwd: dir,
    encoding: 'utf8',
    maxBuffer: 1 << 28,
  });
  const lines = out.split('\0').filter(Boolean);
  return new Map(lines.map((l) => [l.slice(l.indexOf('\t') + 1), l.split(/\s/)[2]]));
}

/** The same, without what stays private: `git archive` leaves out export-ignore files and folders. */
export function published(dir) {
  const tar = execFileSync('git', ['archive', 'HEAD'], { cwd: dir, maxBuffer: 1 << 30 });
  const names = execFileSync('tar', ['-t'], { input: tar, encoding: 'utf8', maxBuffer: 1 << 28 });
  const kept = new Set(names.split(/\r?\n/));
  return new Map([...tree(dir)].filter(([f]) => kept.has(f)));
}

/** What differs between the published files of `root` and everything in the public copy. */
export function compareCopy(root, target) {
  const [want, have] = [published(root), tree(target)];
  return [
    ...[...want]
      .filter(([f, id]) => have.get(f) !== id)
      .map(([f]) => `${f} is ${have.has(f) ? 'old' : 'missing'}`),
    ...[...have.keys()].filter((f) => !want.has(f)).map((f) => `${f} must not be there`),
  ];
}

function main() {
  const args = process.argv.slice(2);
  const value = (name) => {
    const i = args.indexOf(name);
    if (i < 0) return undefined;
    if (!args[i + 1]) throw new Error(`${name} needs a value`);
    return args[i + 1];
  };
  const root = resolve(import.meta.dirname, '..');
  const [tag, copy] = [value('--tag'), value('--public')];
  const release = args.includes('--release') || !!tag || !!copy;
  const read = (f) => readFileSync(join(root, f), 'utf8');
  const { version, problems } = findProblems(read, { release, tag });
  const dirty = (dir, extra = []) =>
    execFileSync('git', ['status', '--porcelain', ...extra], { cwd: dir, encoding: 'utf8' }).trim();
  const uncommitted = () => dirty(root, ['--untracked-files=no']);

  const reviewed = value('--reviewed');
  if (reviewed) {
    const parts = reviewed.split(',').map((p) => p.trim());
    const left = REVIEW.filter((p) => !parts.includes(p));
    if (left.length) throw new Error(`not reviewed yet: ${left.join(', ')}`);
    if (uncommitted()) throw new Error('commit first: the review is of a commit');
    const review = { version, source: fingerprint(tree(root)), reviewed: REVIEW };
    writeFileSync(join(root, REVIEW_FILE), `${JSON.stringify(review, null, 2)}\n`);
    console.log(`check-release: review of ${version} written to ${REVIEW_FILE}, commit it`);
    return;
  }

  // Tracked files that are still there (a deleted one may not be committed yet).
  const files = execFileSync('git', ['ls-files', '-z'], { cwd: root, encoding: 'utf8' })
    .split('\0')
    .filter((f) => f && existsSync(join(root, f)));
  problems.push(...docProblems(read, files));
  if (release) {
    if (uncommitted()) problems.push('uncommitted changes');
    const review = existsSync(join(root, REVIEW_FILE)) ? read(REVIEW_FILE) : '';
    problems.push(...reviewProblems(review, version, fingerprint(tree(root))));
    // The private work log is not in the public repository.
    if (existsSync(join(root, 'docs/PROGRESS.md')))
      problems.push(...openNotes(read('docs/PROGRESS.md')));
  }

  if (copy) {
    const target = resolve(copy);
    if (dirty(target)) problems.push(`${copy}: uncommitted or untracked files`);
    problems.push(...compareCopy(root, target).map((p) => `${copy}: ${p}`));
    const terms = join(root, '.private-terms');
    if (!existsSync(terms)) problems.push('.private-terms is missing, so names are not checked');
    const scan = spawnSync(
      process.execPath,
      [join(root, 'scripts/check-secrets.mjs'), '--history', '--terms', terms, target],
      { encoding: 'utf8' },
    );
    if (scan.status !== 0) problems.push(scan.stderr.trim() || 'the secret scan did not run');
  }

  if (problems.length) {
    console.error(
      `check-release: NOT ready, ${problems.length} problem(s)\n${problems.join('\n')}`,
    );
    process.exit(1);
  }
  console.log(
    `check-release: ${version} ok${copy ? ' (public copy matches, history scanned)' : ''}`,
  );
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) main();
