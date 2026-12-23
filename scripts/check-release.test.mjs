import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { compareCopy, findProblems, isHigher } from './check-release.mjs';

const repo = (over = {}) => {
  const v = '1.2.0';
  const files = {
    'apps/desktop/package.json': `{"version":"${v}"}`,
    'apps/desktop/src-tauri/tauri.conf.json': `{"version":"${v}"}`,
    'apps/desktop/src-tauri/Cargo.toml': `[package]\nversion = "${v}"\n`,
    'crates/devhub-core/Cargo.toml': `[package]\nversion = "${v}"\n`,
    'crates/devhub-testserver/Cargo.toml': `[package]\nversion = "${v}"\n`,
    'Cargo.lock': ['devhub', 'devhub-core', 'devhub-testserver']
      .map((c) => `[[package]]\nname = "${c}"\nversion = "${v}"\n`)
      .join('\n'),
    'docs/demo.html': `<small class="num" title="DevHub version">v${v} · local</small>`,
    'README.md': `![Version](https://img.shields.io/badge/version-${v}-6C5CE7)`,
    'CHANGELOG.md': `# Changelog\n\n## ${v} — 2026-01-02\n\n- New\n\n## 1.1.0 — 2026-01-01\n\n- Old\n`,
    ...over,
  };
  return (f) => files[f];
};
const problems = (over, opts) => findProblems(repo(over), opts).problems;

test('a complete release passes', () => {
  assert.deepEqual(problems({}, { release: true, tag: 'v1.2.0' }), []);
});

test('one file left on another version fails', () => {
  assert.match(problems({ 'README.md': 'version-1.1.0-' })[0], /README/);
  assert.match(problems({ 'docs/demo.html': '<small>v1.1.0 · local</small>' })[0], /demo/);
  assert.match(
    problems({ 'apps/desktop/src-tauri/tauri.conf.json': '{"version":"1.1.0"}' })[0],
    /tauri/,
  );
  assert.equal(problems({ 'Cargo.lock': '' }).length, 3);
});

test('"Unreleased" on top is fine between releases, not for a release', () => {
  const log = '## Unreleased\n\n- Next\n\n## 1.2.0 — 2026-01-02\n\n- New\n';
  assert.deepEqual(problems({ 'CHANGELOG.md': log }), []);
  assert.match(problems({ 'CHANGELOG.md': log }, { release: true })[0], /still on top/);
});

test('the changelog needs a date, entries and a higher version', () => {
  const run = (log) => problems({ 'CHANGELOG.md': log }, { release: true });
  assert.match(run('## 1.2.0\n\n- New\n')[0], /YYYY-MM-DD/);
  assert.match(run('## 1.2.0 — 2026-01-02\n')[0], /no changes/);
  assert.match(
    run('## 1.2.0 — 2026-01-02\n\n- New\n\n## 1.2.0 — 2026-01-01\n\n- Old\n')[0],
    /not higher/,
  );
});

test('a tag must match the version', () => {
  assert.match(problems({}, { tag: 'v1.3.0' })[0], /does not match/);
});

test('versions compare by number, not by text', () => {
  assert.ok(isHigher('1.10.0', '1.9.9'));
  assert.ok(!isHigher('1.2.0', '1.2.0'));
  assert.ok(!isHigher('1.9.0', '2.0.0'));
});

test('the public copy: private folders stay out, old, missing and leaked files are found', () => {
  const make = (files) => {
    const dir = mkdtempSync(join(tmpdir(), 'devhub-release-'));
    const git = (...a) => execFileSync('git', a, { cwd: dir });
    git('init', '-q');
    for (const [f, text] of Object.entries(files)) {
      mkdirSync(dirname(join(dir, f)), { recursive: true });
      writeFileSync(join(dir, f), text);
    }
    git('add', '-A');
    git('-c', 'user.name=t', '-c', 'user.email=', 'commit', '-qm', 'x');
    return dir;
  };
  const open = {
    '.gitattributes': 'private/ export-ignore\nLOG.md export-ignore\n',
    'a.txt': 'new',
    'b.txt': 'b',
  };
  const root = make({ ...open, 'LOG.md': 'mine', 'private/deep/c.txt': 'mine' });
  assert.deepEqual(compareCopy(root, make(open)), []);
  const { 'b.txt': _, ...rest } = open;
  assert.deepEqual(compareCopy(root, make({ ...rest, 'a.txt': 'old', 'LOG.md': 'mine' })), [
    'a.txt is old',
    'b.txt is missing',
    'LOG.md must not be there',
  ]);
});
