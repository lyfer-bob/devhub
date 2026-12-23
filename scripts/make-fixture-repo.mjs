// Builds a small deterministic git repo for tests:
//   main ── merge of fix/DEV-139, tag v1.0.0, a rename, a binary file, 1 commit ahead of origin/main
//   feature/DEV-142 (checked out, pushed to origin) ── 2 commits off main
// Usage: node scripts/make-fixture-repo.mjs <dir>   (dir must not exist or be empty)
import { execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync, readdirSync, existsSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

export function makeFixtureRepo(dir) {
  const root = resolve(dir);
  const repo = join(root, 'work');
  const origin = join(root, 'origin.git');
  if (existsSync(root) && readdirSync(root).length) throw new Error(`${root} is not empty`);
  mkdirSync(repo, { recursive: true });
  let t = 1764806400; // 2025-12-04T00:00:00Z
  const env = {
    PATH: process.env.PATH,
    HOME: root,
    GIT_CONFIG_NOSYSTEM: '1',
    GIT_CONFIG_GLOBAL: join(root, 'gitconfig'),
  };
  writeFileSync(
    env.GIT_CONFIG_GLOBAL,
    '[init]\n\tdefaultBranch = main\n[commit]\n\tgpgsign = false\n[tag]\n\tgpgsign = false\n',
  );
  const git = (args, author = 'Alex', cwd = repo) => {
    t += 3600;
    return execFileSync('git', args, {
      cwd,
      env: {
        ...env,
        GIT_AUTHOR_NAME: author,
        GIT_AUTHOR_EMAIL: `${author.toLowerCase()}@example.com`,
        GIT_COMMITTER_NAME: author,
        GIT_COMMITTER_EMAIL: `${author.toLowerCase()}@example.com`,
        GIT_AUTHOR_DATE: `${t} +0700`,
        GIT_COMMITTER_DATE: `${t} +0700`,
      },
      encoding: 'utf8',
    });
  };
  const write = (p, s) => {
    mkdirSync(join(repo, p, '..'), { recursive: true });
    writeFileSync(join(repo, p), s);
  };
  const commit = (msg, author) => {
    git(['add', '-A'], author);
    git(['commit', '-q', '-m', msg], author);
  };

  git(['init', '-q', '-b', 'main']);
  write('README.md', '# Fixture\n');
  write('src/app.ts', 'export function handle(body) {\n  return body.data;\n}\n');
  commit('init: add README and app');
  write('src/util.ts', 'export const add = (a, b) => a + b;\n');
  commit('feat: add util', 'Sam');

  git(['checkout', '-q', '-b', 'feature/DEV-142']);
  write('src/auth.ts', 'export function login(user) {\n  return user;\n}\n');
  commit('feat(auth): add login rate limit', 'Claude');
  write(
    'src/auth.ts',
    'export function login(user) {\n  if (!user.token) throw new Error("no token");\n  return user;\n}\n',
  );
  commit('feat(auth): validate refresh token', 'Claude');

  git(['checkout', '-q', 'main']);
  write('package.json', '{ "name": "fixture", "version": "1.0.1" }\n');
  commit('chore: bump dependencies (v1.0.1) [x+y]', 'Sam');
  git(['checkout', '-q', '-b', 'fix/DEV-139']);
  write(
    'src/app.ts',
    'export function handle(body) {\n  if (!body) return null;\n  return body.data;\n}\n',
  );
  commit('fix(api): handle empty payload');
  git(['checkout', '-q', 'main']);
  git(['merge', '-q', '--no-ff', '-m', "Merge branch 'fix/DEV-139'", 'fix/DEV-139']);
  git(['tag', '-a', 'v1.0.0', '-m', 'release v1.0.0']);

  git(['clone', '-q', '--bare', repo, origin], 'Alex', root);
  git(['remote', 'add', 'origin', origin]);
  git(['fetch', '-q', 'origin']);
  git(['branch', '-q', '-u', 'origin/main', 'main']);
  git(['push', '-q', 'origin', 'feature/DEV-142']);
  git(['branch', '-q', '-u', 'origin/feature/DEV-142', 'feature/DEV-142']);
  git(['remote', 'set-head', 'origin', 'main']);

  git(['mv', 'src/util.ts', 'src/helpers.ts']);
  writeFileSync(
    join(repo, 'logo.png'),
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0, 0, 0, 0x0d, 1, 2, 3]),
  );
  commit('refactor: rename util to helpers, add logo', 'Kim');
  git(['checkout', '-q', 'feature/DEV-142']);
  return { repo, origin };
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const dir = process.argv[2];
  if (!dir) {
    console.error('usage: node scripts/make-fixture-repo.mjs <dir>');
    process.exit(1);
  }
  console.log(makeFixtureRepo(dir).repo);
}
