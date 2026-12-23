// Builds a large synthetic git repo for the Git Viewer performance budget:
//   50,000 commits across up to 12 parallel lanes with branches and merges (deterministic),
//   ~1,900 branch refs, and branch `perf-200-files` whose tip changes 200 files.
// Uses `git fast-import`, so it takes a few seconds.
// Usage: node scripts/make-perf-repo.mjs <dir> [commits]
import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

/** Small deterministic PRNG so every run builds the same history. */
function mulberry32(seed) {
  return () => {
    seed |= 0;
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export function makePerfRepo(dir, total = 50_000) {
  const repo = resolve(dir);
  if (existsSync(repo) && readdirSync(repo).length) throw new Error(`${repo} is not empty`);
  mkdirSync(repo, { recursive: true });
  const env = { ...process.env, GIT_CONFIG_NOSYSTEM: '1', GIT_CONFIG_GLOBAL: '/dev/null' };
  execFileSync('git', ['init', '-q', '-b', 'main', repo], { env });

  const rand = mulberry32(42);
  const chunks = [];
  const data = (s) => `data ${Buffer.byteLength(s)}\n${s}\n`;
  let mark = 0;
  let time = 1_600_000_000;
  /** Open lanes: ref name + tip mark. Lane 0 is main and never closes. */
  const lanes = [{ ref: 'main', tip: 0 }];
  let laneSeq = 0;

  const commit = (lane, msg, merge = null, files = [[`f${mark % 500}.txt`, `${mark}\n`]]) => {
    mark += 1;
    time += 60;
    const who = ['Alex', 'Sam', 'Kim', 'Claude'][mark % 4];
    let s = `commit refs/heads/${lane.ref}\nmark :${mark}\n`;
    s += `author ${who} <${who.toLowerCase()}@example.com> ${time} +0700\n`;
    s += `committer ${who} <${who.toLowerCase()}@example.com> ${time} +0700\n`;
    s += data(msg);
    if (lane.tip) s += `from :${lane.tip}\n`;
    if (merge) s += `merge :${merge}\n`;
    for (const [p, c] of files) s += `M 644 inline ${p}\n${data(c)}`;
    chunks.push(s);
    lane.tip = mark;
  };

  commit(lanes[0], 'init');
  while (mark < total - 1) {
    const r = rand();
    if (r < 0.04 && lanes.length < 12) {
      // Branch off a random lane.
      const from = lanes[Math.floor(rand() * lanes.length)];
      const lane = { ref: `feat-${++laneSeq}`, tip: from.tip };
      lanes.push(lane);
      commit(lane, `feat: start ${lane.ref}`);
    } else if (r < 0.08 && lanes.length > 1) {
      // Merge a feature lane into another lane (usually main) and close it.
      const i = 1 + Math.floor(rand() * (lanes.length - 1));
      const [src] = lanes.splice(i, 1);
      const into = rand() < 0.7 ? lanes[0] : lanes[Math.floor(rand() * lanes.length)];
      commit(into, `Merge branch '${src.ref}' into ${into.ref}`, src.tip);
    } else {
      const lane = lanes[Math.floor(rand() * lanes.length)];
      commit(lane, `change ${mark} on ${lane.ref}`);
    }
  }
  // One commit that touches 200 files of 120 lines each.
  const files = [];
  for (let i = 0; i < 200; i++) {
    const lines = [];
    for (let j = 0; j < 120; j++) lines.push(`export const v${i}_${j} = ${j} * ${i}; // line ${j}`);
    files.push([`gen/file${String(i).padStart(3, '0')}.ts`, lines.join('\n') + '\n']);
  }
  commit({ ref: 'perf-200-files', tip: lanes[0].tip }, 'perf: 200 files', null, files);

  const res = spawnSync('git', ['fast-import', '--quiet'], {
    cwd: repo,
    env,
    input: chunks.join(''),
    maxBuffer: 1 << 30,
  });
  if (res.status !== 0) throw new Error(`fast-import failed: ${res.stderr}`);
  execFileSync('git', ['checkout', '-q', '-f', 'main'], { cwd: repo, env });
  return { repo, commits: mark, branches: laneSeq + 2 };
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const dir = process.argv[2];
  if (!dir) {
    console.error('usage: node scripts/make-perf-repo.mjs <dir> [commits]');
    process.exit(1);
  }
  const t = Date.now();
  const out = makePerfRepo(dir, Number(process.argv[3] ?? 50_000));
  console.log(
    `${out.repo}: ${out.commits} commits, ${out.branches} branches in ${Date.now() - t} ms`,
  );
}
