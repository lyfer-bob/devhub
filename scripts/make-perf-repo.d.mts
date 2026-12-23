/** Builds the large synthetic repo described in make-perf-repo.mjs. */
export function makePerfRepo(
  dir: string,
  total?: number,
): { repo: string; commits: number; branches: number };
