import { describe, expect, it } from 'vitest';
import { BOTTOM, LaneLayout, TOP, type GraphRow, type LayoutCommit } from './lanes';
import { budget } from '../../../lib/budget';

/**
 * Walk the drawn segments down from each commit and check every parent edge lands on the
 * parent's node, and that nothing dangles. This is what "graph matches git" means visually.
 */
function verify(commits: LayoutCommit[], rows: GraphRow[]) {
  const rowOf = new Map(commits.map((c, i) => [c.sha, i]));
  const segs = (r: GraphRow, half: number) => {
    const res: [number, number][] = [];
    for (let i = 0; i < r.segs.length; i += 4)
      if (r.segs[i] === half) res.push([r.segs[i + 1]!, r.segs[i + 2]!]);
    return res;
  };
  commits.forEach((c, i) => {
    for (const p of c.parents) {
      const target = rowOf.get(p);
      if (target === undefined) continue; // parent outside this window
      // Start: bottom segments leaving the node.
      const starts = segs(rows[i]!, BOTTOM)
        .filter(([from]) => from === rows[i]!.lane)
        .map(([, to]) => to);
      const reached = starts.some((startLane) => {
        let lane = startLane;
        for (let r = i + 1; r <= target; r++) {
          const top = segs(rows[r]!, TOP).filter(([from]) => from === lane);
          if (!top.length) return false;
          const [, to] = top[0]!;
          if (r === target) return to === rows[r]!.lane;
          if (to === rows[r]!.lane) return false; // swallowed by another commit
          const bottom = segs(rows[r]!, BOTTOM).filter(([from, t]) => from === to && t === to);
          if (!bottom.length) return false;
          lane = to;
        }
        return false;
      });
      expect(reached, `${c.sha} → ${p}`).toBe(true);
    }
  });
}

const C = (sha: string, ...parents: string[]): LayoutCommit => ({ sha, parents });

describe('LaneLayout', () => {
  it('lays out a straight line in lane 0', () => {
    const commits = [C('c', 'b'), C('b', 'a'), C('a')];
    const rows = new LaneLayout().push(commits);
    expect(rows.map((r) => r.lane)).toEqual([0, 0, 0]);
    verify(commits, rows);
  });

  it('branch + merge (the fixture shape)', () => {
    const commits = [
      C('m2', 'm1'),
      C('m1', 'main', 'fix'),
      C('fix', 'bump'),
      C('feat2', 'feat1'),
      C('feat1', 'util'),
      C('main', 'bump'),
      C('bump', 'util'),
      C('util', 'init'),
      C('init'),
    ];
    // topo order needs children first: fix appears before main? use git's real order instead
    const rows = new LaneLayout().push(commits);
    verify(commits, rows);
    expect(rows[1]!.merge).toBe(true);
    expect(new Set(rows.map((r) => r.lane)).size).toBeGreaterThan(1);
  });

  it('is incremental: pushing in pages equals pushing at once', () => {
    const commits = randomDag(400, 7);
    const all = new LaneLayout().push(commits);
    const l = new LaneLayout();
    const paged = [
      ...l.push(commits.slice(0, 123)),
      ...l.push(commits.slice(123, 301)),
      ...l.push(commits.slice(301)),
    ];
    expect(paged).toEqual(all);
  });

  it('connects every parent in random DAGs with merges and many branches', () => {
    for (const seed of [1, 2, 3, 4, 5]) {
      const commits = randomDag(600, seed);
      verify(commits, new LaneLayout().push(commits));
    }
  });

  it('reuses free lanes so width stays bounded', () => {
    const commits = randomDag(3000, 11);
    const l = new LaneLayout();
    l.push(commits);
    expect(l.maxLanes).toBeLessThan(40);
  });

  it('lays out 50k commits fast', () => {
    const commits = randomDag(50_000, 3);
    const l = new LaneLayout();
    const t = performance.now();
    l.push(commits);
    const ms = performance.now() - t;
    console.log(`50k commits: ${ms.toFixed(0)} ms, ${l.maxLanes} lanes`);
    expect(ms).toBeLessThan(budget(500));
  });
});

/** Random history in topo order (newest first): a main line plus short-lived merged branches. */
function randomDag(n: number, seed: number): LayoutCommit[] {
  let s = seed;
  const rnd = () => (s = (s * 1103515245 + 12345) % 2 ** 31) / 2 ** 31;
  // Build oldest → newest, then reverse.
  const out: LayoutCommit[] = [];
  const heads: string[] = [];
  let id = 0;
  const mk = (parents: string[]) => {
    const sha = `c${id++}`;
    out.push({ sha, parents });
    return sha;
  };
  let main = mk([]);
  while (id < n) {
    const r = rnd();
    if (r < 0.08 && heads.length < 12) heads.push(main);
    if (heads.length && r > 0.5) {
      const i = Math.floor(rnd() * heads.length);
      heads[i] = mk([heads[i]!]);
    }
    if (heads.length && r > 0.85) {
      const i = Math.floor(rnd() * heads.length);
      main = mk([main, heads[i]!]);
      heads.splice(i, 1);
    } else {
      main = mk([main]);
    }
  }
  // Order children before parents: reverse creation order is a valid topo order.
  return out.reverse();
}

describe('LaneLayout on real git history', async () => {
  const { execFileSync } = await import('node:child_process');
  const { mkdtempSync, rmSync } = await import('node:fs');
  const { tmpdir } = await import('node:os');
  const { join } = await import('node:path');
  const { makeFixtureRepo } = await import('../../../../../../scripts/make-fixture-repo.mjs');

  const logOf = (cwd: string): LayoutCommit[] =>
    execFileSync('git', ['log', '--all', '--topo-order', '--format=%H %P'], {
      cwd,
      encoding: 'utf8',
    })
      .trim()
      .split('\n')
      .map((l) => {
        const [sha, ...parents] = l.split(' ');
        return { sha: sha!, parents: parents.filter(Boolean) };
      });

  it('every parent edge of the fixture repo connects', () => {
    const dir = mkdtempSync(join(tmpdir(), 'devhub-lanes-'));
    try {
      const { repo } = makeFixtureRepo(join(dir, 'fx'));
      const commits = logOf(repo);
      const rows = new LaneLayout().push(commits);
      verify(commits, rows);
      // Same number of lanes git log --graph needs at its widest: main, feature, fix.
      expect(new LaneLayout().push(commits).some((r) => r.lane === 1)).toBe(true);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  it('every parent edge of this project repo connects', () => {
    const commits = logOf(join(__dirname, '../../../../../..'));
    verify(commits, new LaneLayout().push(commits));
  });
});
