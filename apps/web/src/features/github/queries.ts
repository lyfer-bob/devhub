import { useQuery } from '@tanstack/react-query';
import { prsByBranch } from '@devhub/shared';
import { useMemo } from 'react';
import { api } from '../../lib/api';

import { useConnections } from '../../shell/useConnections';

export const ghKey = ['github', 'state'] as const;

export function useGitHub() {
  return useQuery({ queryKey: ghKey, queryFn: api.github.state, staleTime: 30_000 });
}

/** PRs of a repo by branch name. Shares the ['git', id] prefix so git.changed refreshes it. */
export function useRepoPrs(repoId: number | null | undefined) {
  const conns = useConnections();
  const on = conns.data?.find((c) => c.id === 'github')?.state === 'on';
  const q = useQuery({
    queryKey: ['git', repoId, 'github', on],
    queryFn: () => api.github.repo(repoId!),
    enabled: repoId != null && on,
    staleTime: 60_000,
    refetchInterval: on ? 120_000 : false,
  });
  const byBranch = useMemo(() => prsByBranch(q.data?.prs ?? []), [q.data]);
  return { ...q, byBranch, on };
}
