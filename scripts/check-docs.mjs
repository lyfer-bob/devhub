// The part of `pnpm check:release` that compares docs/demo.html, the docs and .env.example with
// the source, so they cannot fall behind it unseen. What only a person can judge is recorded in
// docs/release-review.json (see docs/RELEASING.md, step 3).
import { createHash } from 'node:crypto';
import { posix } from 'node:path';

/** One spelling for a CSS value: no spaces, 'quotes', .5 instead of 0.5. */
const squash = (s) => s.replace(/\b0\./g, '.').replace(/\s+/g, '').replace(/"/g, "'");
const all = (text, re) => [...text.matchAll(re)].map((m) => m[1]);

/** What differs between two lists, in words. */
function differ(what, want, have) {
  if (!want.length) return [`${what}: nothing to compare with, the source moved (check-docs.mjs)`];
  const out = [
    ...want.filter((x) => !have.includes(x)).map((x) => `${what}: missing or different: ${x}`),
    ...have.filter((x) => !want.includes(x)).map((x) => `${what}: not in the app: ${x}`),
  ];
  return out.length || want.join() === have.join() ? out : [`${what}: another order`];
}

/** The pages as "Group / Name / subtitle / Thai subtitle", in sidebar order. */
function pages(text) {
  const field = (s, k) => s.match(new RegExp(`\\b${k}: ?'([^']*)'`))?.[1] ?? '?';
  return all(text, /\{\s*id: ?'\w+',([^}]*)\}/g).map((s) =>
    [field(s, 'group').toLowerCase(), field(s, 'name'), field(s, 'sub'), field(s, 'th')].join(
      ' / ',
    ),
  );
}

/** The CSS variables of a theme, as "--name: value". */
function tokens(css, start) {
  const from = css.search(start);
  const block = from < 0 ? '' : css.slice(css.indexOf('{', from) + 1, css.indexOf('}', from));
  return [...block.replace(/\/\*[\s\S]*?\*\//g, '').matchAll(/(--[\w-]+)\s*:\s*([^;]+)/g)].map(
    (m) => `${m[1]}: ${squash(m[2])}`,
  );
}

/** What the demo, the docs and the settings example say that the source does not, or the reverse. */
export function docProblems(read, files) {
  const demo = read('docs/demo.html');
  const css = read('packages/ui/src/styles/tokens.css');
  const app = read('packages/shared/src/pages.ts');
  const list = (text) => text.slice(text.search(/const PAGES\b/));
  const demoPages = list(demo);
  const out = differ(
    'demo.html pages',
    pages(list(app)),
    pages(demoPages.slice(0, demoPages.indexOf('];'))),
  );

  for (const [name, start] of [
    ['dark', /:root[^{]*\{/],
    ['light', /\[data-theme=["']light["']\]\s*\{/],
  ]) {
    const have = tokens(demo, start);
    const want = tokens(css, start);
    if (!want.length) out.push(`tokens.css: no ${name} theme found (check-docs.mjs)`);
    out.push(
      ...want
        .filter((x) => !have.includes(x))
        .map((x) => `demo.html ${name} theme: missing or different: ${x}`),
    );
  }
  for (const url of all(
    demo,
    /(?:<(?:link|script|img|iframe)\b[^>]*?(?:href|src)=|@import\s*|url\()["']?(https?:[^"')\s>]+)/g,
  ))
    out.push(`demo.html loads ${url}: it must work alone and offline`);

  const bot = read('crates/devhub-core/src/telegram/text.rs');
  const commands = all(
    bot.slice(bot.indexOf('pub fn commands()'), bot.indexOf('pub struct Command')),
    /\(\s*"(\/[a-z]+)"/g,
  );
  if (!commands.length) out.push('telegram/text.rs: no commands found (check-docs.mjs)');
  for (const f of ['docs/demo.html', 'docs/PLAN.md'])
    for (const c of commands)
      if (!new RegExp(`${c}(?![a-z])`).test(read(f))) out.push(`${f}: bot command ${c} is missing`);

  const env = read('crates/devhub-core/src/envfile.rs');
  out.push(
    ...differ(
      '.env.example keys',
      all(env.slice(0, env.indexOf('\n];')), /"(DEVHUB_\w+)"/g),
      all(read('.env.example'), /^#? ?(DEVHUB_\w+)=/gm),
    ),
  );

  const scripts = new Set(
    files
      .filter((f) => /(^|\/)package\.json$/.test(f))
      .flatMap((f) => Object.keys(JSON.parse(read(f)).scripts ?? {})),
  );
  const known = (path) => files.includes(path) || files.some((f) => f.startsWith(`${path}/`));
  for (const f of files.filter((x) => x.endsWith('.md'))) {
    const text = read(f);
    for (const link of [
      ...all(text, /\]\(([^)#\s]+)(?:#[^)]*)?\)/g),
      ...all(text, /<img[^>]+src="([^"]+)"/g),
    ]) {
      if (/^[a-z]+:/i.test(link)) continue;
      const path = posix.join(posix.dirname(f), decodeURI(link)).replace(/\/$/, '');
      if (!known(path)) out.push(`${f}: broken link ${link}`);
    }
    for (const code of all(text, /```(?:bash|powershell)\n([\s\S]*?)```/g))
      for (const s of all(code, /\bpnpm (?:--filter \S+ )?([a-z][\w:-]*)/g))
        if (!scripts.has(s) && !['install', 'exec'].includes(s))
          out.push(`${f}: there is no "pnpm ${s}"`);
  }
  return out;
}

/** Everything a person looks through before a release. Each needs its own look. */
export const REVIEW = ['source', 'demo', 'screenshots', 'comments', 'docs', 'config', 'security'];
export const REVIEW_FILE = 'docs/release-review.json';

/** A fingerprint of what ships: the source without its tests. `tree`: path → blob id. */
export function fingerprint(tree) {
  const h = createHash('sha256');
  for (const [f, id] of [...tree].sort(([a], [b]) => (a < b ? -1 : 1)))
    if (
      /^(apps|crates|packages)\/|^\.env\.example$/.test(f) &&
      !/(^|\/)(e2e|tests|fakes|devhub-testserver)\/|\.test\.\w+$/.test(f)
    )
      h.update(`${f} ${id}\n`);
  return h.digest('hex').slice(0, 16);
}

/** Problems with the recorded review: it must be complete and of this very source. */
export function reviewProblems(text, version, print) {
  const again = `look through ${REVIEW.join(', ')} again (docs/RELEASING.md, step 3)`;
  if (!text) return [`${REVIEW_FILE} is missing: ${again}`];
  const r = JSON.parse(text);
  if (r.version !== version) return [`${REVIEW_FILE} is of ${r.version}: ${again}`];
  if (r.source !== print) return [`the source changed after the review: ${again}`];
  const left = REVIEW.filter((x) => !r.reviewed?.includes(x));
  return left.length ? [`${REVIEW_FILE}: not reviewed: ${left.join(', ')}`] : [];
}

/** Lines of the private work log that still say something is open. */
export const openNotes = (log) =>
  log
    .split('\n')
    .filter((l) => /\bOPEN:/.test(l))
    .map((l) => `docs/PROGRESS.md: ${l.slice(l.indexOf('OPEN:'), l.indexOf('OPEN:') + 140)}`);
