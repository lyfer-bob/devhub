import assert from 'node:assert/strict';
import { test } from 'node:test';
import { docProblems, fingerprint, openNotes, REVIEW, reviewProblems } from './check-docs.mjs';

const base = {
  'packages/shared/src/pages.ts': `export const PAGES: readonly PageMeta[] = [
  { id: 'home', path: '/', name: 'Home', sub: 'Today', th: 'วันนี้', group: 'general', goKey: 'h' },
  { id: 'calendar', path: '/calendar', name: 'Calendar', sub: 'Google', th: 'กูเกิล', group: 'work' },
];`,
  'packages/ui/src/styles/tokens.css': `:root {
  --bg: #000; /* page */
  --soft: rgba(1, 2, 3, 0.5);
}
[data-theme='light'] {
  --bg: #fff;
}`,
  'docs/demo.html': `<style>:root{--bg:#000;--soft:rgba(1,2,3,.5);--own:1px}[data-theme="light"]{--bg:#fff}</style>
<a href="https://example.com">a link may leave the page</a>
<script>const PAGES = [
  {id:'home', name:'Home', sub:'Today', th:'วันนี้', ic:'home', group:'General'},
  {id:'cal', name:'Calendar', sub:'Google', th:'กูเกิล', ic:'cal', group:'Work'}
];
const bot = ['/task <id>', '/tasks'];</script>`,
  'docs/PLAN.md': '`/task`, `/tasks`',
  'crates/devhub-core/src/telegram/text.rs': `pub fn commands() {
  ("/task", "<id>"), (
    "/tasks", "") }
pub struct Command`,
  'crates/devhub-core/src/envfile.rs': `pub const KEYS = &[("DEVHUB_A", "a"), ("DEVHUB_B", "b"),\n];\n"DEVHUB_NOPE"`,
  '.env.example': 'DEVHUB_A=1\nDEVHUB_B=\n',
  'package.json': '{"scripts":{"check":"x"}}',
  'README.md':
    '[plan](docs/PLAN.md#top) [docs](docs/) [web](https://x.test)\n```bash\npnpm check\n```',
};
const problems = (over = {}) => {
  const files = { ...base, ...over };
  return docProblems((f) => files[f], Object.keys(files));
};
const change = (file, from, to) => {
  assert.ok(base[file].includes(from));
  return problems({ [file]: base[file].replace(from, to) });
};

test('a demo and docs that agree with the source pass', () => {
  assert.deepEqual(problems(), []);
});

test('the demo has the pages of the app: names, texts, groups and order', () => {
  assert.match(change('docs/demo.html', "sub:'Google'", "sub:'Old'").join(), /pages.*Google/);
  assert.match(
    change('docs/demo.html', "group:'Work'", "group:'Tools'").join(),
    /work \/ Calendar/,
  );
  const swapped = base['docs/demo.html'].replace(/(\{id:'home'.*\}),\n(.*\})/, '$2,\n$1');
  assert.deepEqual(problems({ 'docs/demo.html': swapped }), ['demo.html pages: another order']);
});

test('the demo has the colours and sizes of the app, in both themes, and loads nothing', () => {
  assert.match(change('docs/demo.html', '--bg:#000', '--bg:#111')[0], /dark theme.*--bg: #000/);
  assert.match(change('docs/demo.html', '--bg:#fff', '--bg:#eee')[0], /light theme/);
  assert.match(
    change('docs/demo.html', '<style>', '<link href="https://fonts.test/a.css"><style>')[0],
    /loads https:\/\/fonts\.test/,
  );
});

test('bot commands and settings keys', () => {
  // "/tasks" does not stand in for "/task".
  assert.match(change('docs/PLAN.md', '`/task`, ', '')[0], /PLAN\.md: bot command \/task is/);
  assert.match(change('.env.example', 'DEVHUB_B=', '')[0], /DEVHUB_B/);
  assert.match(change('.env.example', 'DEVHUB_B=', 'DEVHUB_B=\nDEVHUB_C=')[0], /not in the app/);
});

test('links and commands in the docs work', () => {
  assert.match(change('README.md', 'docs/PLAN.md', 'docs/GONE.md')[0], /broken link docs\/GONE/);
  assert.match(change('README.md', 'pnpm check', 'pnpm gone')[0], /no "pnpm gone"/);
});

test('when the source moves the check fails instead of passing empty', () => {
  for (const f of [
    'packages/shared/src/pages.ts',
    'packages/ui/src/styles/tokens.css',
    'crates/devhub-core/src/telegram/text.rs',
    'crates/devhub-core/src/envfile.rs',
  ])
    assert.match(problems({ [f]: 'moved' }).join(), /check-docs\.mjs/, f);
});

test('a review counts only for the source and version it was made of, and only when complete', () => {
  const tree = new Map([
    ['apps/web/src/a.ts', '1'],
    ['apps/web/src/a.test.ts', '1'],
    ['docs/PLAN.md', '1'],
  ]);
  const print = fingerprint(tree);
  assert.equal(fingerprint(new Map([...tree, ['apps/web/src/a.test.ts', '2']])), print);
  assert.notEqual(fingerprint(new Map([...tree, ['apps/web/src/a.ts', '2']])), print);

  const text = (over) =>
    JSON.stringify({ version: '1.2.0', source: print, reviewed: REVIEW, ...over });
  assert.deepEqual(reviewProblems(text(), '1.2.0', print), []);
  assert.match(reviewProblems('', '1.2.0', print)[0], /missing/);
  assert.match(reviewProblems(text(), '1.3.0', print)[0], /is of 1\.2\.0/);
  assert.match(reviewProblems(text(), '1.2.0', 'other')[0], /changed after the review/);
  assert.match(reviewProblems(text({ reviewed: ['source'] }), '1.2.0', print)[0], /demo/);
});

test('open notes in the work log are found', () => {
  assert.deepEqual(openNotes('- done\n- 2026 — x. OPEN: demo.html lacks the picker'), [
    'docs/PROGRESS.md: OPEN: demo.html lacks the picker',
  ]);
});
