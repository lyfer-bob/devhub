import { QueryClient } from '@tanstack/react-query';

export const queryClient = new QueryClient({
  defaultOptions: {
    queries: { staleTime: 30_000, retry: 1, refetchOnWindowFocus: false },
  },
});

export const qk = {
  connections: ['connections'] as const,
  /** Under `connections`, so `connections.changed` refreshes it too. */
  claudeUpdate: ['connections', 'claude-update'] as const,
  settings: ['settings'] as const,
  health: ['health'] as const,
  repos: ['repos'] as const,
  clone: ['repo-clone'] as const,
  /** Everything under ['git', repoId] is invalidated when the repo changes on disk. */
  git: (repoId: number, ...rest: (string | number | null)[]) => ['git', repoId, ...rest] as const,
};
