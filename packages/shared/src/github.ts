// GitHub (PR / CI status). Sign-in reuses the GitHub CLI login already on the machine
// (`gh auth token`): the token is read on demand by the core and never stored or shown.

export interface GitHubState {
  /** `gh` was found on PATH. */
  ghInstalled: boolean;
  connected: boolean;
  /** GitHub login, e.g. "octocat". */
  account: string | null;
  error: string | null;
}

export type CheckState = 'SUCCESS' | 'FAILURE' | 'PENDING' | 'ERROR' | 'EXPECTED';
export type PullState = 'OPEN' | 'MERGED' | 'CLOSED';

export interface PullInfo {
  number: number;
  title: string;
  /** https://github.com/… only. */
  url: string;
  state: PullState;
  draft: boolean;
  /** Head branch name (local branches match on this). */
  branch: string;
  /** CI rollup of the PR's last commit; null when it has no checks. */
  checks: CheckState | null;
  /** APPROVED / CHANGES_REQUESTED / REVIEW_REQUIRED, or null. */
  review: string | null;
  updatedAt: string;
}

export interface RepoGitHub {
  /** "owner/name" when the repo's origin is on github.com, else null. */
  slug: string | null;
  connected: boolean;
  prs: PullInfo[];
  error: string | null;
}

/** Newest PR per branch: open beats merged beats closed, then most recently updated. */
export function prsByBranch(prs: PullInfo[]): Map<string, PullInfo> {
  const rank = { OPEN: 0, MERGED: 1, CLOSED: 2 } as const;
  const out = new Map<string, PullInfo>();
  for (const p of prs) {
    const cur = out.get(p.branch);
    if (
      !cur ||
      rank[p.state] < rank[cur.state] ||
      (rank[p.state] === rank[cur.state] && p.updatedAt > cur.updatedAt)
    )
      out.set(p.branch, p);
  }
  return out;
}
