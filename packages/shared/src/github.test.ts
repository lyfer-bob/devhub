import { describe, expect, it } from 'vitest';
import { prsByBranch, type PullInfo } from './github';

describe('prsByBranch', () => {
  const pr = (
    n: number,
    branch: string,
    state: PullInfo['state'],
    updatedAt: string,
  ): PullInfo => ({
    number: n,
    title: `PR ${n}`,
    url: `https://github.com/a/b/pull/${n}`,
    state,
    draft: false,
    branch,
    checks: null,
    review: null,
    updatedAt,
  });
  it('prefers the open PR, then the newest', () => {
    const m = prsByBranch([
      pr(1, 'feat', 'MERGED', '2026-12-09'),
      pr(2, 'feat', 'OPEN', '2026-12-01'),
      pr(3, 'fix', 'CLOSED', '2026-12-01'),
      pr(4, 'fix', 'CLOSED', '2026-12-05'),
    ]);
    expect(m.get('feat')?.number).toBe(2);
    expect(m.get('fix')?.number).toBe(4);
  });
});
